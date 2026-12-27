#!/usr/bin/env bash
set -euo pipefail

export RPIMONITOR_E2E_SUT=rust

# Enable each test individually once its behaviour is implemented in Rust.
run_tests() {
    local target="$1"
    shift
    cargo test --manifest-path tests/rust-e2e/Cargo.toml --test "$target" -- "$@" --exact
}

run_tests cli_help \
    short_help_option_displays_usage_on_stderr \
    long_help_option_displays_usage_on_stderr
