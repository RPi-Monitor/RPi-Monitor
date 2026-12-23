#!/usr/bin/env bash
set -euo pipefail

export RPIMONITOR_E2E_SUT=rust

for TARGET in cli_help; do
    cargo test --manifest-path tests/rust-e2e/Cargo.toml --test ${TARGET}
done
