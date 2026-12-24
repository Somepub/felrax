#!/usr/bin/env bash
# Keep the release ABI independent of the GitHub runner's distribution.
set -euo pipefail

docker build --tag felrax-linux-build:jammy - <<'DOCKERFILE'
FROM ubuntu:22.04
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    ca-certificates git build-essential pkg-config clang libclang-dev cmake \
    libfontconfig1-dev libudev-dev protobuf-compiler libprotobuf-dev
RUN test "$(getconf GNU_LIBC_VERSION)" = "glibc 2.35"
ENV PATH="/opt/rust/bin:${PATH}"
DOCKERFILE

# Reuse the pinned toolchain and Cargo downloads, but link with Jammy's system libraries.
cache=()
if [[ "${RUSTC_WRAPPER:-}" == sccache ]]; then
    cache+=(-v "$(command -v sccache):/usr/local/bin/sccache:ro"
        -e RUSTC_WRAPPER -e SCCACHE_GHA_ENABLED -e ACTIONS_RESULTS_URL
        -e ACTIONS_CACHE_URL -e ACTIONS_RUNTIME_TOKEN)
fi

docker run --rm --user "$(id -u):$(id -g)" \
    -v "$PWD:/workspace" -w /workspace \
    -v "$(rustc --print sysroot):/opt/rust:ro" \
    -v "${CARGO_HOME:-$HOME/.cargo}:/cargo" \
    -e CARGO_HOME=/cargo -e HOME=/tmp -e CARGO_INCREMENTAL -e CARGO_TERM_COLOR \
    -e RUST_BACKTRACE "${cache[@]}" felrax-linux-build:jammy \
    cargo build --locked --release -p felrax-desktop -p felrax-desktop-sdk
