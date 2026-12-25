# syntax=docker/dockerfile:1
#
# Deterministic build and execution environments for njavac.
#
# Shared stages isolate the reference JDK from the Rust build. The Rust tests get
# only its classes, which the compiler reads. Final targets then add only the
# capabilities needed by deterministic Rust tests, fixture acceptance,
# verification, or benchmarking.
#
# Caching:
#   * cargo registry + target/ -> cache mounts, so dependency and incremental
#     compilation are reused; only changed sources recompile.
#
# Determinism:
#   * GraalVM 25.0.2 archives are selected by architecture and SHA-256 verified.
#   * Base images are digest-pinned; Rust dependencies use `cargo build --locked`.

# ---- Fetch and verify the reference JDK -------------------------------------
FROM debian:bookworm-slim@sha256:7b140f374b289a7c2befc338f42ebe6441b7ea838a042bbd5acbfca6ec875818 AS jdk-fetch
ARG TARGETARCH
RUN apt-get update && apt-get install -y --no-install-recommends curl ca-certificates \
    && rm -rf /var/lib/apt/lists/* \
    && case "$TARGETARCH" in \
         amd64) archive=graalvm-community-jdk-25.0.2_linux-x64_bin.tar.gz; \
                sha=e0be791c8fda4d03b6b0a0cb824fef3149736170057b3a515252b44419606af0 ;; \
         arm64) archive=graalvm-community-jdk-25.0.2_linux-aarch64_bin.tar.gz; \
                sha=b4580d9f223d0a4b3a1757e58b18ff4c1db950e67e105fc5cb741457d2384a71 ;; \
         *) echo "unsupported architecture: $TARGETARCH" >&2; exit 1 ;; \
       esac \
    && curl -fsSL "https://github.com/graalvm/graalvm-ce-builds/releases/download/jdk-25.0.2/$archive" -o /tmp/graalvm.tar.gz \
    && echo "$sha  /tmp/graalvm.tar.gz" | sha256sum -c - \
    && mkdir -p /opt/graalvm \
    && tar -xzf /tmp/graalvm.tar.gz --strip-components=1 -C /opt/graalvm

# ---- Runnable reference environment -----------------------------------------
FROM debian:bookworm-slim@sha256:7b140f374b289a7c2befc338f42ebe6441b7ea838a042bbd5acbfca6ec875818 AS reference
COPY --from=jdk-fetch /opt/graalvm /opt/graalvm
ENV JAVA_HOME=/opt/graalvm
ENV JAVAC=$JAVA_HOME/bin/javac
ENV JAVA=$JAVA_HOME/bin/java

# ---- Precompiled observer classes -------------------------------------------
FROM reference AS observe-classes
COPY tools/Observe.java /opt/njavac/tools/Observe.java
RUN "$JAVA_HOME/bin/javac" -d /opt/njavac/tools /opt/njavac/tools/Observe.java

# ---- Pinned Rust toolchain, formatting, and lint policy ---------------------
FROM rust:1.95-slim-bookworm@sha256:d7482085ff5b415f84dba5647ae71606650bdef00db7aeb69f4b3d170c3e4082 AS rust-toolchain
RUN rustup component add --toolchain 1.95.0 rustfmt clippy \
    && rustfmt --version \
    && cargo clippy --version
WORKDIR /src

# ---- Combined pinned dev environment (Rust + GraalVM, bind-mounted checkout)
FROM rust-toolchain AS dev
COPY --from=jdk-fetch /opt/graalvm /opt/graalvm
ENV JAVA_HOME=/opt/graalvm
ENV JAVAC=$JAVA_HOME/bin/javac
ENV JAVA=$JAVA_HOME/bin/java
ENV PATH="$JAVA_HOME/bin:$PATH"
WORKDIR /work

# ---- Parallel hermetic Rust checks and release build ------------------------
FROM rust-toolchain AS rust-src
ENV CARGO_HOME=/cargo-home
COPY Cargo.toml Cargo.lock rust-toolchain.toml rustfmt.toml ./
COPY crates ./crates

FROM rust-src AS rust-format-check
RUN cargo fmt --all -- --check && touch /fmt.ok

FROM rust-src AS rust-clippy
RUN --mount=type=cache,id=njavac-cargo-home,target=/cargo-home \
    --mount=type=cache,id=njavac-target-clippy,target=/src/target,sharing=locked \
    cargo clippy --workspace --all-targets --locked -- -D warnings \
    && touch /clippy.ok

FROM rust-src AS rust-build
# target/ is a cache mount (not in the layer), so copy the binaries out to a
# real path for downstream capability targets.
RUN --mount=type=cache,id=njavac-cargo-home,target=/cargo-home \
    --mount=type=cache,id=njavac-target-release,target=/src/target,sharing=locked \
    cargo build --release --locked --workspace \
    && mkdir -p /out \
    && cp target/release/njavac target/release/benchmark \
          target/release/benchmark_alloc /out/

FROM rust-src AS test
COPY fixtures ./fixtures
COPY --from=jdk-fetch /opt/graalvm/lib/modules /opt/graalvm/lib/modules
ENV JAVA_HOME=/opt/graalvm
RUN --mount=type=cache,id=njavac-cargo-home,target=/cargo-home \
    --mount=type=cache,id=njavac-target-test,target=/src/target,sharing=locked \
    cargo test --locked --workspace --lib --bins --tests \
    && touch /test.ok

# ---- Isolated release acceptance and benchmark image ------------------------
FROM reference AS acceptance
WORKDIR /work
# Marks this as the controlled harness so `benchmark` will produce timings.
ENV NJAVAC_IN_CONTAINER=1
COPY fixtures ./fixtures
COPY corpus ./corpus
COPY --from=observe-classes /opt/njavac/tools /opt/njavac/tools
ENV NJAVAC_OBSERVER=/opt/njavac/tools
COPY --from=rust-build /out/njavac    /usr/local/bin/njavac
COPY --from=rust-build /out/benchmark /usr/local/bin/benchmark
COPY --from=rust-build /out/benchmark_alloc /usr/local/bin/benchmark_alloc
ENTRYPOINT ["benchmark", "--njavac", "/usr/local/bin/njavac", "--alloc-helper", "/usr/local/bin/benchmark_alloc"]

# ---- Hermetic CI gate (pulls all parallel Rust check stamps + acceptance) ---
FROM acceptance AS ci
COPY --from=rust-format-check /fmt.ok /tmp/fmt.ok
COPY --from=rust-clippy /clippy.ok /tmp/clippy.ok
COPY --from=test /test.ok /tmp/test.ok
RUN rm -f /tmp/fmt.ok /tmp/clippy.ok /tmp/test.ok
# A compiler that hangs must fail the gate.
ENTRYPOINT ["timeout", "300", "benchmark", "--njavac", "/usr/local/bin/njavac", "--alloc-helper", "/usr/local/bin/benchmark_alloc"]
