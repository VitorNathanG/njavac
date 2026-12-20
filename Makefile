# njavac - the single command surface. Behavioral and deterministic checks run
# through Docker: the configured GraalVM javac and JVM in the built image are the
# behavioral reference, and every compiler build or execution uses an explicit
# target from Dockerfile.
#
#   make correctness [FILE=fixtures/x/F.java]  # fresh behavioral check: javac oracle, JVM verifier, determinism
#   make observe-verify                         # verify persistent JVM observer protocol and structural checks
#   make boundary-verify                        # verify generated compiler boundary programs (javac-matched and candidate-only)
#   make fmt                                    # format all Rust through the pinned Docker toolchain
#   make fmt-check                              # verify Rust formatting without modifying the checkout
#   make clippy                                 # run workspace clippy lints through the pinned Docker toolchain
#   make test                                   # workspace tests and fresh behavioral fixture check
#   make test-full                              # complete deterministic repository gate
#   make benchmark                              # controlled performance/resource report only
#   make benchmark-help                         # benchmark modes, controls, and binary help
#   make probe       FILE=Probe.java            # disassemble a source with the reference javac (diagnostic javap)
#   make inspect     FILE=Probe.java            # compile a source with njavac and inspect via javap
#   make image                                  # build the fixture-acceptance image

IMAGE           ?= njavac-acceptance
REFERENCE_IMAGE ?= njavac-reference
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
$(foreach t,$(filter test test-full benchmark observe-verify boundary-verify,$(MAKECMDGOALS)),$(error $(t) does not accept FILE; use make correctness FILE=$(FILE)))
endif
RUST_UID   := $(shell id -u)
RUST_GID   := $(shell id -g)

.PHONY: help test test-full image reference-image rust-toolchain-image fmt fmt-check clippy benchmark-help probe inspect correctness observe-verify boundary-verify benchmark

help:  ## show this help
	@grep -E '^[a-z-]+:.*##' $(MAKEFILE_LIST) | sed -E 's/:.*## /\t/' | sort

image:  ## build the fixture-acceptance Docker image
	docker build --target acceptance -t $(IMAGE) .

reference-image:
	docker build --target reference -t $(REFERENCE_IMAGE) .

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

test-full: test  ## run every deterministic pass/fail repository check
	docker run --rm --user "$(BENCH_UID):$(BENCH_GID)" $(IMAGE) --verify-observer
	docker run --rm --user "$(BENCH_UID):$(BENCH_GID)" $(IMAGE) --verify-boundaries
	docker run --rm $(IMAGE) --verify-instrumentation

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

observe-verify: image  ## verify persistent JVM observer protocol, timeout restart, and structural checks
	docker run --rm --user "$(BENCH_UID):$(BENCH_GID)" $(IMAGE) --verify-observer

boundary-verify: image  ## verify generated compiler boundary programs (javac-matched and candidate-only) under -Xverify:all
	docker run --rm --user "$(BENCH_UID):$(BENCH_GID)" $(IMAGE) --verify-boundaries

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
