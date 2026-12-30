# njavac - Docker-backed developer, CI, and benchmark command surface.
# Every build, lint, test, and behavioral check runs inside the pinned
# Rust 1.95.0 and GraalVM CE 25.0.2 container toolchains.
#
#   make test [FILE=fixtures/x/F.java or a directory] [TEST=pat]  # full compiler validation (or focused fixture/test)
#   make corpus [FILE=corpus/x]                    # programs that the compilers refuse or treat differently
#   make fmt                                       # format all Rust with the pinned toolchain
#   make gate                                      # everything before a commit: make ci, then make speed
#   make compare BASE=commit [FILE=path]           # messages and class files of njavac against those of a commit
#   make ci                                        # hermetic release CI build and full verification
#   make probe       FILE=Probe.java               # disassemble a source, or a directory of sources, with reference javac via javap
#   make inspect     FILE=Probe.java               # compile a source, or a directory of sources, with njavac and inspect via javap
#   make speed                                     # lines per second of njavac, with files and in memory
#   make benchmark                                 # controlled release performance/resource report
#   make benchmark-help                            # benchmark modes, controls, and binary help
#   make clean-cache                               # remove local Docker cargo/target cache volumes

IMAGE          ?= njavac-acceptance
CI_IMAGE       ?= njavac-ci
DEV_IMAGE_TAG   = $(shell (sha256sum Dockerfile rust-toolchain.toml 2>/dev/null || shasum -a 256 Dockerfile rust-toolchain.toml) | (sha256sum 2>/dev/null || shasum -a 256) | cut -c1-12)
DEV_IMAGE       = njavac-dev:$(DEV_IMAGE_TAG)
CHECKOUT_HASH   = $(shell printf '%s' "$(CURDIR)" | (sha256sum 2>/dev/null || shasum -a 256) | cut -c1-12)
DEV_TARGET_VOL ?= njavac-dev-target-$(CHECKOUT_HASH)
DEV_CARGO_VOL  ?= njavac-dev-cargo

# Performance controls reduce same-host noise: pin one core, fix memory, no swap.
BENCH_CPU ?= 2
BENCH_MEM ?= 2g
SAMPLES   ?= 5
WARMUP    ?= 2
ROUNDS    ?= 100
ALLOCATION_ROUNDS ?= 1
RESULTS   ?= benchmark-results
BENCH_REVISION := $(shell git rev-parse HEAD 2>/dev/null)$(shell test -z "$$(git status --porcelain)" || printf '%s' -dirty)
BENCH_TIMESTAMP := $(shell date -u +%Y%m%dT%H%M%SZ)
BENCH_RUN_ID := $(shell printf '%s' $$$$)
RESULT_FILE ?= benchmark-$(BENCH_REVISION)-$(BENCH_TIMESTAMP)-$(BENCH_RUN_ID).json
BENCH_HOST_CPU := $(shell sysctl -n machdep.cpu.brand_string 2>/dev/null || uname -m)
BENCH_POWER_MODE ?= $(shell command -v pmset >/dev/null || { echo unknown; exit; }; \
	if pmset -g batt | grep -q "AC Power"; then source=AC; else source=battery; fi; \
	case "$$(pmset -g | awk '/lowpowermode/ {print $$2}')" in (0) mode=off;; (1) mode=on;; (*) mode=unknown;; esac; \
	echo "$$source power, low power mode $$mode")
SPEED_SAMPLES ?= 31
# The lowest accepted speed of the fastest run in memory, in thousands of lines per second. Other
# power modes have none.
SPEED_MINIMUM ?= $(shell case "$(BENCH_POWER_MODE)" in \
	("AC power, low power mode off") echo 450;; ("AC power, low power mode on") echo 224;; esac)
HOST_UID  := $(shell id -u)
HOST_GID  := $(shell id -g)
FILE      ?=
# A compiler that hangs must fail the gate.
HARNESS_SECONDS = 300
TEST      ?=
BASE      ?=

EFFECTIVE_GOALS := $(if $(MAKECMDGOALS),$(MAKECMDGOALS),help)

ifneq ($(strip $(BASE)),)
$(foreach t,$(filter-out compare,$(EFFECTIVE_GOALS)),$(error $(t) does not accept BASE; use make compare BASE=$(BASE)))
endif
ifneq ($(strip $(FILE)),)
$(foreach t,$(filter-out test corpus compare probe inspect,$(EFFECTIVE_GOALS)),$(error $(t) does not accept FILE; use make test FILE=$(FILE)))
ifneq ($(filter -%,$(FILE)),)
$(error FILE must be a file or directory path, not an option: $(FILE))
endif
ifneq ($(strip $(TEST)),)
$(error FILE and TEST cannot be combined; pass one to make test)
endif
endif
ifneq ($(strip $(TEST)),)
$(foreach t,$(filter-out test,$(EFFECTIVE_GOALS)),$(error $(t) does not accept TEST; use make test TEST=$(TEST)))
ifneq ($(filter -%,$(TEST)),)
$(error TEST must be a test filter pattern, not an option: $(TEST))
endif
endif

comma := ,
FILE_ARGUMENT = $(if $(strip $(FILE)),'$(subst ','\'',$(FILE))')

# A target can add options for docker in DEV_OPTIONS.
DEV_OPTIONS =
DEV_RUN_RO = docker run --rm $(DEV_OPTIONS) \
	--env CARGO_HOME=/cargo-home \
	--mount type=bind,source="$(CURDIR)",target=/work,readonly \
	--mount type=volume,source="$(DEV_TARGET_VOL)",target=/target \
	--mount type=volume,source="$(DEV_CARGO_VOL)",target=/cargo-home \
	"$(DEV_IMAGE)"

COMPILE_OBSERVE_SH = obs_ver="$$("$$JAVA_HOME/bin/javac" -fullversion 2>&1)"; \
	obs_src="$$(sha256sum tools/Observe.java)"; \
	obs_key="$$(printf "%s\n%s\n" "$$obs_ver" "$$obs_src" | sha256sum)"; \
	obs_dir="/target/observe-classes/$${obs_key%% *}"; \
	if [ ! -f "$$obs_dir/Observe.class" ]; then \
	  mkdir -p /target/observe-classes; \
	  obs_tmp="$$(mktemp -d /target/observe-classes/.tmp.XXXXXX)"; \
	  if ! "$$JAVA_HOME/bin/javac" -d "$$obs_tmp" tools/Observe.java; then rm -rf "$$obs_tmp"; exit 1; fi; \
	  if ! mv -T "$$obs_tmp" "$$obs_dir" 2>/dev/null; then rm -rf "$$obs_tmp"; fi; \
	  test -f "$$obs_dir/Observe.class"; \
	fi; \
	printf "%s" "$$obs_dir" > "$$logs/obs_dir"

# Replace the only argument, a source file or a directory, by the arguments for a compiler. The
# library of a directory, in class-path directly in it, is compiled to $$d/class-path first. One
# at a deeper place stops the command.
SELECT_SOURCES_SH = mkdir "$$d/classes" "$$d/class-path"; \
	if [ -d "$$1" ]; then \
	  IFS="$$(printf "\n\t")"; root="$$(realpath --relative-to=. "$$1")"; library="$$root/class-path"; \
	  case "/$$root/" in */class-path/*) library=;; esac; \
	  if [ -n "$$library" ]; then \
	    other="$$(find "$$root" -path "$$library" -prune -o -type d -name class-path -print)"; \
	    if [ -n "$$other" ]; then echo "select one program: $$other is a library in $$root" >&2; exit 2; fi; \
	  fi; \
	  if [ -d "$$library" ]; then \
	    "$$JAVA_HOME/bin/javac" -d "$$d/class-path" $$(find "$$library" -name "*.java" | LC_ALL=C sort); \
	    set -- -cp "$$d/class-path" $$(find "$$root" -path "$$library" -prune -o -name "*.java" -print | LC_ALL=C sort); \
	  else \
	    set -- $$(find "$$root" -name "*.java" | LC_ALL=C sort); \
	  fi; \
	fi

# Build the harness and run it with the arguments $(1).
define RUN_HARNESS
	@$(DEV_RUN_RO) sh -eu -c ' \
	  logs=$$(mktemp -d); trap "rm -rf \"$$logs\"" EXIT; \
	  ($(COMPILE_OBSERVE_SH)) >"$$logs/observe.log" 2>&1 & p_obs=$$!; \
	  (exec 9>/target/.dev.lock && flock 9 \
	    && cargo build --locked --bin njavac --bin benchmark --target-dir /target/dev \
	    && mkdir -p "$$logs/bin" \
	    && cp /target/dev/debug/njavac /target/dev/debug/benchmark "$$logs/bin/") >"$$logs/build.log" 2>&1 & p_build=$$!; \
	  fail=0; \
	  for pair in "observe:$$p_obs" "build:$$p_build"; do \
	    name="$${pair%%:*}"; pid="$${pair##*:}"; \
	    if ! wait "$$pid"; then echo "=== FAIL $$name ===" >&2; cat "$$logs/$$name.log" >&2; fail=1; fi; \
	  done; \
	  [ "$$fail" -eq 0 ] || exit 1; \
	  obs_dir=$$(cat "$$logs/obs_dir"); \
	  timeout $(HARNESS_SECONDS) "$$logs/bin/benchmark" \
	    --njavac "$$logs/bin/njavac" \
	    --observer "$$obs_dir" \
	    "$$@" \
	' _ $(1)
endef

.PHONY: help dev-image image test corpus compare-base compare fmt gate ci probe inspect speed benchmark benchmark-help clean-cache

help:  ## show this help
	@grep -E '^[a-z-]+:.*##' $(MAKEFILE_LIST) | sed -E 's/:.*## /\t/' | sort

dev-image:
	@img="$(DEV_IMAGE)"; \
	if ! docker image inspect "$$img" >/dev/null 2>&1; then \
	  docker build --target dev -t "$$img" .; \
	fi

image:
	docker build --target acceptance -t $(IMAGE) .

test: dev-image  ## run full compiler validation in Docker (supports FILE= or TEST= for focused runs)
ifneq ($(strip $(FILE)),)
	$(call RUN_HARNESS,--no-performance $(FILE_ARGUMENT))
else ifneq ($(strip $(TEST)),)
	@$(DEV_RUN_RO) sh -eu -c ' \
	  exec 9>/target/.dev.lock; flock 9; \
	  exec cargo test --locked --workspace --lib --bins --tests --target-dir /target/dev -- "$$1" \
	' _ '$(subst ','\'',$(TEST))'
else
	@$(DEV_RUN_RO) sh -eu -c ' \
	  logs=$$(mktemp -d); trap "rm -rf \"$$logs\"" EXIT; \
	  (cargo fmt --all -- --check) >"$$logs/fmt.log" 2>&1 & p_fmt=$$!; \
	  (cargo clippy --workspace --all-targets --locked --target-dir /target/clippy -- -D warnings) >"$$logs/clippy.log" 2>&1 & p_clippy=$$!; \
	  ($(COMPILE_OBSERVE_SH)) >"$$logs/observe.log" 2>&1 & p_obs=$$!; \
	  (exec 9>/target/.dev.lock && flock 9 \
	    && cargo test --no-run --locked --workspace --lib --bins --tests --target-dir /target/dev \
	    && cargo build --locked --workspace --bins --target-dir /target/dev \
	    && mkdir -p "$$logs/bin" \
	    && cp /target/dev/debug/njavac /target/dev/debug/benchmark /target/dev/debug/benchmark_alloc "$$logs/bin/") >"$$logs/build.log" 2>&1 & p_build=$$!; \
	  fail=0; \
	  for pair in "fmt:$$p_fmt" "clippy:$$p_clippy" "observe:$$p_obs" "build:$$p_build"; do \
	    name="$${pair%%:*}"; pid="$${pair##*:}"; \
	    if ! wait "$$pid"; then echo "=== FAIL $$name ===" >&2; cat "$$logs/$$name.log" >&2; fail=1; fi; \
	  done; \
	  [ "$$fail" -eq 0 ] || exit 1; \
	  obs_dir=$$(cat "$$logs/obs_dir"); \
	  (exec 9>/target/.dev.lock && flock 9 \
	    && cargo test --locked --workspace --lib --bins --tests --target-dir /target/dev) >"$$logs/test.log" 2>&1 & p_test=$$!; \
	  (timeout $(HARNESS_SECONDS) "$$logs/bin/benchmark" \
	    --njavac "$$logs/bin/njavac" \
	    --alloc-helper "$$logs/bin/benchmark_alloc" \
	    --observer "$$obs_dir" \
	    --verify-all) >"$$logs/verify.log" 2>&1 & p_verify=$$!; \
	  fail=0; \
	  if ! wait "$$p_test"; then echo "=== FAIL workspace tests ===" >&2; cat "$$logs/test.log" >&2; fail=1; fi; \
	  if ! wait "$$p_verify"; then echo "=== FAIL verify-all ===" >&2; cat "$$logs/verify.log" >&2; fail=1; fi; \
	  [ "$$fail" -eq 0 ] || exit 1; \
	  echo "  PASS  fmt, clippy, workspace tests"; \
	  cat "$$logs/verify.log" \
	'
endif

corpus: dev-image  ## run the programs that the compilers refuse or treat differently (supports FILE=)
	$(call RUN_HARNESS,--corpus $(FILE_ARGUMENT))

# The compiler of BASE is kept in COMPARE_DIR; a new development image builds it again. FILE can be
# outside the checkout. A directory keeps its name, because one with a source file of its name is one
# program. For a file, its directory shows whether it belongs to such a program.
ifneq ($(filter compare compare-base,$(EFFECTIVE_GOALS)),)
COMPARE_COMMIT := $(shell git rev-parse --verify --quiet --end-of-options '$(subst ','\'',$(BASE))^{commit}')
ifeq ($(COMPARE_COMMIT),)
$(error BASE must name a commit: make compare BASE=<commit> [FILE=<directory or .java>])
endif
COMPARE_DIR := /target/compare/$(COMPARE_COMMIT)-$(DEV_IMAGE_TAG)
ifneq ($(strip $(FILE)),)
COMPARE_SOURCE := $(shell test -e $(FILE_ARGUMENT) && realpath $(FILE_ARGUMENT))
ifeq ($(COMPARE_SOURCE),)
$(error FILE does not exist: $(FILE))
endif
COMPARE_SOURCE := '$(subst ','\'',$(COMPARE_SOURCE))'
COMPARE_NAME   := $(shell test -d $(COMPARE_SOURCE) || basename $(COMPARE_SOURCE))
ifneq ($(COMPARE_NAME),)
COMPARE_SOURCE := $(shell dirname $(COMPARE_SOURCE))
COMPARE_SOURCE := '$(subst ','\'',$(COMPARE_SOURCE))'
endif
COMPARE_TARGET := '/given-programs/$(subst ','\'',$(shell basename $(COMPARE_SOURCE)))'
endif
endif

# The lock comes before the sources: they get the current time, and cargo builds only sources that
# are newer than its last build, which can be one of another commit.
compare-base: DEV_OPTIONS = --interactive
compare-base: dev-image
	@git archive --format=tar "$(COMPARE_COMMIT)" | $(DEV_RUN_RO) sh -eu -c ' \
	  exec 9>/target/.dev.lock; flock 9; \
	  if [ -x "$$1/njavac" ]; then exit; fi; \
	  mkdir /tmp/base; tar -xmf - -C /tmp/base; cd /tmp/base; \
	  cargo build --quiet --locked --bin njavac --target-dir /target/compare/build; \
	  mkdir -p "$$1"; \
	  cp /target/compare/build/debug/njavac "$$1/njavac.new"; \
	  mv "$$1/njavac.new" "$$1/njavac" \
	' _ "$(COMPARE_DIR)"

compare: DEV_OPTIONS = $(if $(COMPARE_SOURCE),--mount type=bind$(comma)source=$(COMPARE_SOURCE)$(comma)target=$(COMPARE_TARGET)$(comma)readonly)
compare: compare-base  ## compare njavac with that of a commit: make compare BASE=HEAD (supports FILE=)
	$(call RUN_HARNESS,--compare "$(COMPARE_DIR)/njavac" $(COMPARE_TARGET)$(if $(COMPARE_NAME),/'$(subst ','\'',$(COMPARE_NAME))'))

fmt: dev-image  ## format all Rust with the pinned Docker toolchain
	docker run --rm \
	  --user "$(HOST_UID):$(HOST_GID)" \
	  --mount type=bind,source="$(CURDIR)",target=/work \
	  --workdir /work \
	  "$(DEV_IMAGE)" \
	  cargo fmt --all

# One after the other also with -j, because a build beside the measurement would slow it down.
gate:  ## validate a change before a commit: make ci, then make speed
	@set -e; start=$$(date +%s); \
	$(MAKE) --no-print-directory ci; checked=$$(date +%s); \
	$(MAKE) --no-print-directory speed; measured=$$(date +%s); \
	echo "gate passed: checks $$((checked - start)) s, speed $$((measured - checked)) s"; \
	if [ -z "$(SPEED_MINIMUM)" ]; then \
	  echo "The speed was only measured: no minimum applies to $(BENCH_POWER_MODE)."; \
	fi

ci:  ## run the hermetic release CI build and full verification
	docker build --target ci -t $(CI_IMAGE) .
	docker run --rm --user "$(HOST_UID):$(HOST_GID)" $(CI_IMAGE) --verify-all

probe: dev-image  ## disassemble a .java or a directory with reference javac: make probe FILE=Probe.java
	@test -n '$(subst ','\'',$(FILE))' || { echo "usage: make probe FILE=<file.java or directory>"; exit 2; }
	@$(DEV_RUN_RO) sh -eu -c ' \
	  d=$$(mktemp -d); trap "rm -rf \"$$d\"" EXIT; \
	  $(SELECT_SOURCES_SH); \
	  "$$JAVA_HOME/bin/javac" -d "$$d/classes" "$$@" && find "$$d/classes" -name "*.class" -exec "$$JAVA_HOME/bin/javap" -v -p {} + \
	' _ '$(subst ','\'',$(FILE))'

inspect: dev-image  ## compile a .java or a directory with njavac and inspect via javap: make inspect FILE=Probe.java
	@test -n '$(subst ','\'',$(FILE))' || { echo "usage: make inspect FILE=<file.java or directory>"; exit 2; }
	@$(DEV_RUN_RO) sh -eu -c ' \
	  logs=$$(mktemp -d); d=$$(mktemp -d); trap "rm -rf \"$$logs\" \"$$d\"" EXIT; \
	  if ! (exec 9>/target/.dev.lock && flock 9 \
	    && cargo build --locked --bin njavac --target-dir /target/dev \
	    && mkdir -p "$$logs/bin" \
	    && cp /target/dev/debug/njavac "$$logs/bin/") >"$$logs/inspect.log" 2>&1; then \
	    cat "$$logs/inspect.log" >&2; exit 1; \
	  fi; \
	  $(SELECT_SOURCES_SH); \
	  "$$logs/bin/njavac" -d "$$d/classes" "$$@" && find "$$d/classes" -name "*.class" -exec "$$JAVA_HOME/bin/javap" -v -p {} + \
	' _ '$(subst ','\'',$(FILE))'

speed: image  ## measure the lines per second of njavac, with files and in memory
	@docker run --rm --cpuset-cpus=$(BENCH_CPU) --cpus=1 \
	  --memory=$(BENCH_MEM) --memory-swap=$(BENCH_MEM) --pids-limit=256 \
	  --env NJAVAC_BENCH_POWER_MODE="$(BENCH_POWER_MODE)" \
	  $(IMAGE) --speed --samples $(SPEED_SAMPLES) --warmup $(WARMUP) \
	    $(addprefix --minimum ,$(SPEED_MINIMUM))

benchmark-help: image  ## show benchmark modes, Make controls, and in-image binary help
	@printf '%s\n' \
	  'make benchmark' \
	  '  controlled performance/resource JSON report only' \
	  '  use make test or make ci for pass/fail correctness' \
	  'make speed' \
	  '  lines per second of njavac, with files and in memory' \
	  '  SPEED_SAMPLES=$(SPEED_SAMPLES)  WARMUP=$(WARMUP)  SPEED_MINIMUM=$(SPEED_MINIMUM)' \
	  '' \
	  'Make controls (effective values):' \
	  '  BENCH_CPU=$(BENCH_CPU)  BENCH_MEM=$(BENCH_MEM)' \
	  '  SAMPLES=$(SAMPLES)  WARMUP=$(WARMUP)  ROUNDS=$(ROUNDS)' \
	  '  ALLOCATION_ROUNDS=$(ALLOCATION_ROUNDS)' \
	  '  RESULTS=$(RESULTS)  RESULT_FILE=$(RESULT_FILE)' \
	  '  BENCH_POWER_MODE=$(BENCH_POWER_MODE)' \
	  '' \
	  'Fixed Docker controls: one CPU quota, memory=same swap limit, pids=256' \
	  '' \
	  'In-image binary help:'
	docker run --rm --entrypoint benchmark $(IMAGE) --help

benchmark: image  ## run the controlled release performance/resource report
	mkdir -p "$(RESULTS)"
	image_id="$$(docker image inspect --format '{{.Id}}' $(IMAGE))"; \
	docker run --rm \
	  --user "$(HOST_UID):$(HOST_GID)" \
	  --cpuset-cpus=$(BENCH_CPU) --cpus=1 \
	  --memory=$(BENCH_MEM) --memory-swap=$(BENCH_MEM) --pids-limit=256 \
	  --mount type=bind,source="$(CURDIR)/$(RESULTS)",target=/results \
	  --env NJAVAC_BENCH_REVISION="$(BENCH_REVISION)" \
	  --env NJAVAC_BENCH_CPU="$(BENCH_CPU)" --env NJAVAC_BENCH_MEM="$(BENCH_MEM)" \
	  --env NJAVAC_BENCH_HOST_CPU="$(BENCH_HOST_CPU)" \
	  --env NJAVAC_BENCH_POWER_MODE="$(BENCH_POWER_MODE)" \
	  --env NJAVAC_BENCH_IMAGE_ID="$$image_id" \
	  "$$image_id" --samples $(SAMPLES) --warmup $(WARMUP) --rounds $(ROUNDS) \
	    --allocation-rounds $(ALLOCATION_ROUNDS) --json /results/$(RESULT_FILE) && \
	echo "host report: $(RESULTS)/$(RESULT_FILE)"

clean-cache:  ## remove local Docker cargo/target cache volumes
	docker volume rm -f "$(DEV_TARGET_VOL)" "$(DEV_CARGO_VOL)"
