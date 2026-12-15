# njavac — the single command surface. Exact-byte and behavioral reference checks
# run through Docker: only the configured GraalVM javac in the built image is the
# reference, and every compiler build or execution uses an explicit target from
# that Dockerfile (see
# `docs/src/tooling/command-surface.md`).
#
#   make verify      [FILE=fixtures/x/F.java]  # fast gate: njavac vs cached goldens (may be stale)
#   make correctness [FILE=..]                 # fresh authoritative exact fixture check, no timing
#   make record      [FILE=..]                 # re-record goldens (after fixtures/JDK change), then verify
#   make fmt                                    # format all Rust through the pinned Docker toolchain
#   make fmt-check                              # verify Rust formatting without modifying the checkout
#   make test                                  # usual fast validation tier (cached fixtures)
#   make test-full                             # complete deterministic repository gate
#   make benchmark                             # controlled performance/resource report only
#   make benchmark-help                        # benchmark modes, controls, and binary help
#   make probe       FILE=Probe.java           # disassemble a probe with the configured javac (javap -v -p)
#   make src-diff    FILE=Probe.java           # diff BOTH compilers on one source (byte + classdiff + javap)
#   make diff        A=a.class B=b.class       # structural class-file diff, in-container
#   make fuzz        [SEED=n] [COUNT=n]        # differential fuzz; outer batches partition into javac tasks
#   make fuzz-generator-verify                   # fixed strict random validity/coverage gate
#   make fuzz-semantic-verify                    # exhaustive accepted primitive interaction gate
#   make fuzz-census                            # fixed multi-seed 100,000-case differential gate
#   make fuzz-verify [COUNT=n]                 # compare partitioned worker and configured CLI tasks
#   make fuzz-selftest                         # exercise task isolation and outcome/minimizer plumbing
#   make fuzz-observe-verify                   # exercise the persistent execution observer
#   make image                                 # build the fixture-acceptance image
#   make docs                                  # serve the maintainer guide at localhost:3000
#   make docs-build                            # build the maintainer guide through Docker
#   make docs-check                            # build and check internal links through Docker

IMAGE           ?= njavac-acceptance
REFERENCE_IMAGE ?= njavac-reference
FUZZ_IMAGE      ?= njavac-fuzz
RUST_TOOLCHAIN_IMAGE ?= njavac-rust-toolchain
VOLUME          ?= njavac-goldens
GOLDENS         ?= /goldens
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
A         ?=
B         ?=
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
DOCS_IMAGE ?= njavac-docs:mdbook-0.5.4
DOCS_PORT  ?= 3000
DOCS_UID   := $(shell id -u)
DOCS_GID   := $(shell id -g)
RUST_UID   := $(shell id -u)
RUST_GID   := $(shell id -g)

.PHONY: help test test-full image reference-image fuzz-image rust-toolchain-image fmt fmt-check benchmark-help probe src-diff verify correctness record benchmark diff fuzz fuzz-generator-verify fuzz-semantic-verify fuzz-census fuzz-verify fuzz-selftest fuzz-observe-verify docs-image docs docs-build docs-check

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

test: verify  ## run the usual fast validation tier with cached fixtures
	docker build --target test .

test-full: test fuzz-image fuzz-generator-verify fuzz-semantic-verify fuzz-census docs-check  ## run every deterministic pass/fail repository check
	docker run --rm $(IMAGE) --no-performance
	docker run --rm $(IMAGE) --verify-instrumentation
	docker run --rm --user "$(FUZZ_UID):$(FUZZ_GID)" $(FUZZ_IMAGE) --seed 0 --selftest --out-dir /tmp/fuzz-selftest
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
	  'd=$$(mktemp -d); "$$JAVA_HOME/bin/javac" -d "$$d" "$(FILE)" && "$$JAVA_HOME/bin/javap" -v -p "$$d"/*.class'

src-diff: image  ## diff both compilers on ONE source: make src-diff FILE=Probe.java
	@test -n "$(FILE)" || { echo "usage: make src-diff FILE=path/to/Probe.java"; exit 2; }
	@docker run --rm -v "$(CURDIR):/w" -w /w --entrypoint sh $(IMAGE) -c \
	  'jd=$$(mktemp -d); nd=$$(mktemp -d); n=$$(basename "$(FILE)" .java); \
	   "$$JAVA_HOME/bin/javac" -d "$$jd" "$(FILE)" || { echo "javac rejected"; exit 3; }; \
	   njavac -d "$$nd" "$(FILE)" || { echo "njavac rejected"; exit 4; }; \
	   if cmp -s "$$jd/$$n.class" "$$nd/$$n.class"; then echo "IDENTICAL: $$n"; else \
	     echo ">> bytes differ"; classdiff "$$jd/$$n.class" "$$nd/$$n.class" || true; \
	     "$$JAVA_HOME/bin/javap" -c -p "$$jd/$$n.class" > "$$jd/v"; \
	     "$$JAVA_HOME/bin/javap" -c -p "$$nd/$$n.class" > "$$nd/v"; \
	     echo "=== javap -c diff (< javac / > njavac) ==="; diff "$$jd/v" "$$nd/v" || true; \
	   fi'

verify: image  ## fast gate: njavac vs cached goldens (whole suite, or one FILE=path)
	@docker run --rm -v $(VOLUME):$(GOLDENS) --entrypoint sh $(IMAGE) \
	    -c 'ls $(GOLDENS)/*.class >/dev/null 2>&1' \
	  || { echo ">> golden cache empty — recording from the configured javac"; \
	       docker run --rm -v $(VOLUME):$(GOLDENS) $(IMAGE) --record --golden-dir $(GOLDENS); }
	docker run --rm -v $(VOLUME):$(GOLDENS) $(IMAGE) --offline --golden-dir $(GOLDENS) $(FILE)

correctness: image  ## fresh authoritative exact-byte fixture check (no timing)
	docker run --rm $(IMAGE) --no-performance $(FILE)

record: image  ## re-record goldens from the configured javac, then verify
	docker run --rm -v $(VOLUME):$(GOLDENS) $(IMAGE) --record --golden-dir $(GOLDENS)
	docker run --rm -v $(VOLUME):$(GOLDENS) $(IMAGE) --offline --golden-dir $(GOLDENS) $(FILE)

benchmark: image  ## run the controlled performance/resource report (no correctness gate)
	@test -z "$(FILE)" || { echo "benchmark does not accept FILE; use make correctness FILE=$(FILE)"; exit 2; }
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

diff: image  ## structural class-file diff in-container: make diff A=x.class B=y.class
	@test -n "$(A)" && test -n "$(B)" || { echo "usage: make diff A=a.class B=b.class"; exit 2; }
	docker run --rm -v "$(CURDIR):/w" -w /w --entrypoint classdiff $(IMAGE) $(A) $(B)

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

fuzz-census: fuzz-image  ## run the permanent fixed multi-seed 100,000-case differential gate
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

fuzz-verify: fuzz-image  ## compare matching partitioned javac worker and CLI tasks: make fuzz-verify [COUNT=n]
	@mkdir -p "$(CURDIR)/fuzz-out"
	docker run --rm --user "$(FUZZ_UID):$(FUZZ_GID)" -v "$(CURDIR)/fuzz-out:/work/fuzz-out" $(FUZZ_IMAGE) \
	  $(if $(SEED),--seed $(SEED),) --count $(COUNT) $(if $(BATCH),--batch $(BATCH),) --verify-worker

fuzz-selftest: fuzz-image  ## exercise javac task isolation and synthetic outcome/minimizer plumbing
	@mkdir -p "$(CURDIR)/fuzz-out"
	docker run --rm --user "$(FUZZ_UID):$(FUZZ_GID)" -v "$(CURDIR)/fuzz-out:/work/fuzz-out" $(FUZZ_IMAGE) --selftest

fuzz-observe-verify: fuzz-image  ## exercise the persistent JVM observer and its timeout restart
	@mkdir -p "$(CURDIR)/fuzz-out"
	docker run --rm --user "$(FUZZ_UID):$(FUZZ_GID)" -v "$(CURDIR)/fuzz-out:/work/fuzz-out" $(FUZZ_IMAGE) --verify-observer

docs-image:  ## build the pinned mdBook + Mermaid documentation image
	docker build -f docs/Dockerfile -t $(DOCS_IMAGE) .

docs: docs-image  ## serve the maintainer guide at http://localhost:3000 (override DOCS_PORT)
	docker run --rm --init \
	  --user "$(DOCS_UID):$(DOCS_GID)" \
	  --mount type=bind,source="$(CURDIR)",target=/work \
	  --workdir /work \
	  --publish "127.0.0.1:$(DOCS_PORT):3000" \
	  $(DOCS_IMAGE) \
	  mdbook serve docs --hostname 0.0.0.0 --port 3000

docs-build: docs-image  ## build the maintainer guide through Docker
	docker run --rm \
	  --user "$(DOCS_UID):$(DOCS_GID)" \
	  --mount type=bind,source="$(CURDIR)",target=/work \
	  --workdir /work \
	  $(DOCS_IMAGE) \
	  mdbook build docs

docs-check: docs-build  ## validate documentation sources, code references, and rendered links
	docker run --rm \
	  --user "$(DOCS_UID):$(DOCS_GID)" \
	  --mount type=bind,source="$(CURDIR)",target=/work,readonly \
	  --workdir /work \
	  $(DOCS_IMAGE) \
	  sh docs/check-summary.sh
	docker run --rm \
	  --user "$(DOCS_UID):$(DOCS_GID)" \
	  --mount type=bind,source="$(CURDIR)",target=/work,readonly \
	  --workdir /work \
	  $(DOCS_IMAGE) \
	  sh docs/check-code-references.sh
	docker run --rm \
	  --mount type=bind,source="$(CURDIR)/docs/book",target=/input,readonly \
	  lycheeverse/lychee:0.24.2@sha256:e2d19e57cf6ab037026f20b8e449a1f30d9d7f81eef4194763aab2eab20bd28d \
	  --offline --no-progress --include-fragments=anchor-only --root-dir /input /input
