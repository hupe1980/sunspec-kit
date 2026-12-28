# CI sets this for every job. A local gate that does not deny warnings cannot
# reproduce a CI failure.
export RUSTFLAGS := "-D warnings"

default: ci

# Everything CI gates on, runnable locally (site aside).
ci: test lint deny

# Check the tools the recipes need.
doctor:
    #!/usr/bin/env bash
    set -uo pipefail
    for tool in cargo rustup just zola cargo-deny; do
        if command -v "$tool" >/dev/null; then echo "ok       $tool"; else echo "missing  $tool"; fi
    done
    rustup toolchain list | grep -q '^1.85.0' && echo "ok       rust 1.85.0 (MSRV)" || echo "missing  rustup toolchain install 1.85.0"
    rustup target list --installed | grep -q thumbv7em-none-eabihf && echo "ok       target thumbv7em-none-eabihf" || echo "missing  rustup target add thumbv7em-none-eabihf"
    rustup toolchain list | grep -q '^nightly' && echo "ok       nightly (docs)" || echo "missing  rustup toolchain install nightly"

test:
    cargo test --locked --all-features
    cargo +1.85.0 test --locked --all-features
    # The core is `no_std` + `alloc`: it builds for a bare-metal target.
    cargo build --locked --lib --target thumbv7em-none-eabihf

# Against independent SunSpec stacks, as interop.yml does (Docker, with host networking).
interop:
    #!/usr/bin/env bash
    set -euo pipefail
    pin() { sed -n "s/^  $1: //p" .github/workflows/interop.yml; }
    dir="$PWD/target/interop"
    for name in baseline edge altbase der; do
        mkdir -p "$dir/$name"
        docker run --rm "$(pin PYSUNSPEC2)" print-fixture "$name" > "$dir/$name/fixture.json"
    done
    run="docker run --rm --network host -v $dir:$dir:ro"
    SUNSPEC_INTEROP_FIXTURES="$dir" SUNSPEC_INTEROP_PYSUNSPEC2="$run $(pin PYSUNSPEC2)" \
        SUNSPEC_INTEROP_CBSIGMA="$run $(pin CBSIGMA)" \
        cargo test --locked --all-features --test interop -- --nocapture

# Regenerate src/generated.rs from definitions/ (after updating the pin).
generate:
    SUNSPEC_BLESS=1 cargo test --test generate

lint:
    cargo fmt --all -- --check
    cargo clippy --locked --all-targets --all-features -- -D warnings
    # As docs.rs builds it: nightly, every feature, `--cfg docsrs`.
    RUSTDOCFLAGS="-D warnings --cfg docsrs" cargo +nightly doc --locked --all-features --no-deps
    # The crate as published builds on its own (dirty: a local tree has uncommitted work).
    cargo package --locked --allow-dirty

fmt:
    cargo fmt --all

# Licences, advisories, sources (deny.toml).
deny:
    cargo deny --all-features check

# The documentation site (site/).
site:
    zola --root site build
