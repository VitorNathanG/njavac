# njavac - the single command surface. Behavioral and deterministic checks run
# through Docker: the configured GraalVM javac and JVM in the built image are the
# behavioral reference, and every compiler build or execution uses an explicit
# target from Dockerfile.
#
#   make correctness [FILE=fixtures/x/F.java]  # fresh behavioral check: javac oracle, JVM verifier, determinism
#   make fmt                                    # format all Rust through the pinned Docker toolchain
#   make fmt-check                              # verify Rust formatting without modifying the checkout
#   make clippy                                 # run workspace clippy lints through the pinned Docker toolchain
#   make test                                   # workspace tests and fresh behavioral fixture check
#   make test-full                             # complete deterministic repository gate
#   make benchmark                             # controlled performance/resource report only
#   make benchmark-help                        # benchmark modes, controls, and binary help
#   make probe       FILE=Probe.java           # disassemble a source with the reference javac (diagnostic javap)
#   make inspect     FILE=Probe.java           # compile a source with njavac and inspect via javap
#   make fuzz        [SEED=n] [COUNT=n]        # behavioral differential fuzz; outer batches partition into javac tasks
#   make fuzz-generator-verify                   # fixed strict random validity/coverage gate
#   make fuzz-semantic-verify                    # exhaustive accepted primitive interaction gate
#   make fuzz-census                            # fixed multi-seed 100,000-case behavioral differential gate
#   make fuzz-verify [COUNT=n]                 # compare partitioned worker and configured CLI acceptance/classes
#   make fuzz-selftest                         # exercise outcome capture, round-trip, and task-isolation checks
#   make fuzz-observe-verify                   # exercise the persistent execution observer
#   make image                                 # build the fixture-acceptance image

IMAGE           ?= njavac-acceptance
REFERENCE_IMAGE ?= njavac-reference
FUZZ_IMAGE      ?= njavac-fuzz
RUST_TOOLCHAIN_IMAGE ?= njavac-rust-toolchain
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
BENCH_POWER_MODE ?= unknown
BENCH_UID := $(shell id -u)
BENCH_GID := $(shell id -g)
FILE      ?=
ifneq ($(strip $(FILE)),)
$(foreach t,$(filter test test-full benchmark,$(MAKECMDGOALS)),$(error $(t) does not accept FILE; use make correctness FILE=$(FILE)))
endif
# fuzz knobs (the fuzzer is NOT a timing benchmark, so it is not CPU-pinned).
# SEED is unset by default -> a fresh RANDOM seed each run (printed so a finding
# reproduces with `make fuzz SEED=<n>`); set SEED=n to pin it.
SEED      ?=
COUNT     ?= 5000
BATCH     ?=
FUZZFLAGS ?=
FUZZ_UID  := $(shell id -u)
FUZZ_GID  := $(shell id -g)
override FUZZ_GENERATOR_SEED := 9741
override FUZZ_GENERATOR_COUNT := 25000
override FUZZ_SEMANTIC_SCHEDULE := accepted-semantic-core
override FUZZ_SEMANTIC_KEY_COUNT := 1248
override FUZZ_SEMANTIC_WITNESS_COUNT := 2496
override FUZZ_SEMANTIC_FINGERPRINT := f6a9f50ac885845dada88b780abce54ae69cf71c64045681a8f142b55ff6fc94
override FUZZ_CENSUS_SEEDS := 12826305803857784721 0 20260728 7640891576956012809
override FUZZ_CENSUS_COUNT_PER_SEED := 25000
RUST_UID   := $(shell id -u)
RUST_GID   := $(shell id -g)

.PHONY: help test test-full image reference-image fuzz-image rust-toolchain-image fmt fmt-check clippy benchmark-help probe inspect correctness benchmark fuzz fuzz-generator-verify fuzz-semantic-verify fuzz-census fuzz-verify fuzz-selftest fuzz-observe-verify

help:  ## show this help
	@grep -E '^[a-z-]+:.*##' $(MAKEFILE_LIST) | sed -E 's/:.*## /\t/' | sort

image:  ## build the fixture-acceptance Docker image
	docker build --target acceptance -t $(IMAGE) .

reference-image:
	docker build --target reference -t $(REFERENCE_IMAGE) .

fuzz-image:
	docker build --target fuzz -t $(FUZZ_IMAGE) .

rust-toolchain-image:
	docker build --target rust-toolchain -t $(RUST_TOOLCHAIN_IMAGE) .

fmt: rust-toolchain-image  ## format all Rust with the pinned Docker toolchain
	docker run --rm \
	  --user "$(RUST_UID):$(RUST_GID)" \
	  --mount type=bind,source="$(CURDIR)",target=/work \
	  --workdir /work \
	  $(RUST_TOOLCHAIN_IMAGE) \
	  cargo fmt --all

fmt-check:  ## verify Rust formatting with the pinned Docker toolchain
	docker build --target rust-format-check .

clippy:  ## run workspace clippy lints with the pinned Docker toolchain
	docker build --target rust-clippy .

test:  ## run workspace tests and fresh behavioral fixture checks
	docker build --target test .
	$(MAKE) correctness FILE=

test-full: test fuzz-image fuzz-generator-verify fuzz-semantic-verify fuzz-census  ## run every deterministic pass/fail repository check
	docker run --rm $(IMAGE) --verify-instrumentation
	docker run --rm --user "$(FUZZ_UID):$(FUZZ_GID)" $(FUZZ_IMAGE) --seed 0 --selftest
	docker run --rm --user "$(FUZZ_UID):$(FUZZ_GID)" $(FUZZ_IMAGE) --verify-observer
	docker run --rm --user "$(FUZZ_UID):$(FUZZ_GID)" $(FUZZ_IMAGE) --seed 1 --count 257 --batch 64 --verify-worker --out-dir /tmp/fuzz-worker

benchmark-help: image  ## show benchmark modes, Make controls, and in-image binary help
	@printf '%s\n' \
	  'make benchmark' \
	  '  controlled performance/resource JSON report only' \
	  '  use make test-full or make correctness for pass/fail correctness' \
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

probe: reference-image  ## disassemble a .java with the configured javac: make probe FILE=Probe.java
	@test -n "$(FILE)" || { echo "usage: make probe FILE=path/to/Probe.java"; exit 2; }
	docker run --rm -v "$(CURDIR):/w" -w /w --entrypoint sh $(REFERENCE_IMAGE) -c \
	  'd=$$(mktemp -d); "$$JAVA_HOME/bin/javac" -d "$$d" "$$1" && "$$JAVA_HOME/bin/javap" -v -p "$$d"/*.class' _ "$(FILE)"

inspect: image  ## compile a .java with njavac and inspect via javap: make inspect FILE=Probe.java
	@test -n "$(FILE)" || { echo "usage: make inspect FILE=path/to/Probe.java"; exit 2; }
	docker run --rm -v "$(CURDIR):/w" -w /w --entrypoint sh $(IMAGE) -c \
	  'd=$$(mktemp -d); /usr/local/bin/njavac -d "$$d" "$$1" && "$$JAVA_HOME/bin/javap" -v -p "$$d"/*.class' _ "$(FILE)"

correctness: image  ## fresh authoritative behavioral fixture check (whole suite, or one FILE=path)
	@mkdir -p "$(CURDIR)/out"
	docker run --rm --user "$(BENCH_UID):$(BENCH_GID)" \
	  $(if $(FILE),-v "$(CURDIR):/w" -w /w,) \
	  -v "$(CURDIR)/out:/tmp/njavac-benchmark" \
	  $(IMAGE) --no-performance $(if $(FILE),"$(FILE)",)

benchmark: image  ## run the controlled performance/resource report (no correctness gate)
	mkdir -p "$(RESULTS)"
	image_id="$$(docker image inspect --format '{{.Id}}' $(IMAGE))"; \
	docker run --rm \
	  --user "$(BENCH_UID):$(BENCH_GID)" \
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

fuzz: fuzz-image  ## fuzz in outer batches partitioned into javac tasks: make fuzz [SEED=n] [COUNT=n] [BATCH=n]
	@mkdir -p "$(CURDIR)/fuzz-out"
	docker run --rm --user "$(FUZZ_UID):$(FUZZ_GID)" -v "$(CURDIR)/fuzz-out:/work/fuzz-out" $(FUZZ_IMAGE) \
	  $(if $(SEED),--seed $(SEED),) --count $(COUNT) $(if $(BATCH),--batch $(BATCH),) $(FUZZFLAGS)

fuzz-generator-verify: fuzz-image  ## require fixed random generator validity and feature coverage
	@mkdir -p "$(CURDIR)/fuzz-out"
	docker run --rm --user "$(FUZZ_UID):$(FUZZ_GID)" \
	  -v "$(CURDIR)/fuzz-out:/work/fuzz-out" $(FUZZ_IMAGE) \
	  --seed $(FUZZ_GENERATOR_SEED) --count $(FUZZ_GENERATOR_COUNT) \
	  --verify-generator --out-dir /work/fuzz-out/generator-verify

fuzz-semantic-verify: fuzz-image  ## require every accepted primitive semantic interaction
	@mkdir -p "$(CURDIR)/fuzz-out"
	docker run --rm --user "$(FUZZ_UID):$(FUZZ_GID)" \
	  --env FUZZ_SEMANTIC_SCHEDULE=$(FUZZ_SEMANTIC_SCHEDULE) \
	  --env FUZZ_SEMANTIC_KEY_COUNT=$(FUZZ_SEMANTIC_KEY_COUNT) \
	  --env FUZZ_SEMANTIC_WITNESS_COUNT=$(FUZZ_SEMANTIC_WITNESS_COUNT) \
	  --env FUZZ_SEMANTIC_FINGERPRINT=$(FUZZ_SEMANTIC_FINGERPRINT) \
	  -v "$(CURDIR)/fuzz-out:/work/fuzz-out" $(FUZZ_IMAGE) \
	  --seed 0 --verify-semantic --out-dir /work/fuzz-out/semantic-verify

fuzz-census: fuzz-image  ## run the permanent fixed multi-seed 100,000-case behavioral differential gate
	docker run --rm --user "$(FUZZ_UID):$(FUZZ_GID)" $(FUZZ_IMAGE) --count $(FUZZ_CENSUS_COUNT_PER_SEED) \
	  --verify-seed-windows $(foreach seed,$(FUZZ_CENSUS_SEEDS),--census-seed $(seed))
	@mkdir -p "$(CURDIR)/fuzz-out/census"
	@status=0; \
	for seed in $(FUZZ_CENSUS_SEEDS); do \
	  printf '\n=== fuzz census seed %s (%s cases) ===\n' "$$seed" "$(FUZZ_CENSUS_COUNT_PER_SEED)"; \
	  rc=0; \
	  docker run --rm --user "$(FUZZ_UID):$(FUZZ_GID)" \
	    --mount type=bind,source="$(CURDIR)/fuzz-out/census",target=/work/fuzz-census \
	    $(FUZZ_IMAGE) \
	    --seed "$$seed" --count $(FUZZ_CENSUS_COUNT_PER_SEED) --keep-going \
	    --out-dir "/work/fuzz-census/seed-$$seed" || rc=$$?; \
	  if [ "$$rc" -eq 2 ]; then status=2; \
	  elif [ "$$rc" -ne 0 ] && [ "$$status" -eq 0 ]; then status=1; fi; \
	done; \
	exit $$status

fuzz-verify: fuzz-image  ## compare partitioned javac worker and CLI acceptance/classes: make fuzz-verify [COUNT=n]
	@mkdir -p "$(CURDIR)/fuzz-out"
	docker run --rm --user "$(FUZZ_UID):$(FUZZ_GID)" -v "$(CURDIR)/fuzz-out:/work/fuzz-out" $(FUZZ_IMAGE) \
	  $(if $(SEED),--seed $(SEED),) --count $(COUNT) $(if $(BATCH),--batch $(BATCH),) --verify-worker

fuzz-selftest: fuzz-image  ## exercise outcome capture, round-trip determinism, and javac task isolation
	docker run --rm --user "$(FUZZ_UID):$(FUZZ_GID)" $(FUZZ_IMAGE) --selftest

fuzz-observe-verify: fuzz-image  ## exercise the persistent JVM observer and its timeout restart
	docker run --rm --user "$(FUZZ_UID):$(FUZZ_GID)" $(FUZZ_IMAGE) --verify-observer
