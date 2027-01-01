# Testing strategy

This document defines how the Rust port of RPi-Monitor is tested and validated.
Coding rules are in [`CODING_STANDARDS.md`](../CODING_STANDARDS.md); workflow
rules are in [`AGENTS.md`](../AGENTS.md).

## Principles

- **A test must fail without the intended behavior.** Assert the expected
  state or precise error, not merely the absence of a panic.
- **Compatibility is checked against the Perl reference.** The shared black-box
  e2e suite is the primary compatibility oracle for user-observable behavior.
- **Configuration compatibility follows
  [`CODING_STANDARDS.md`](../CODING_STANDARDS.md#perl-compatibility).** Add
  validators incrementally from failing tests; candidate rules are a backlog.
  E2E cases and linked Rust tests are the compatibility record, not a separate
  exhaustive matrix. Security fixes remain separate explicit decisions.
- **Concurrency tests are deterministic.** For module FIFOs and scheduler
  behavior, provoke a stale snapshot (for example a file or value reread then
  rewritten) rather than racing threads.
- **Tests are isolated.** Use temporary directories and clean up after
  themselves; do not depend on shared mutable state or on test execution order.
- **Test through public interfaces where possible.** Avoid tests that depend on
  private implementation details.
- **Documentation and tests in the same commit say the same thing.** A
  guarantee written in `docs/` is verified by a test in that commit.
- **Keep code modular and testable.** Functions should be small and decoupled
  enough to be tested and mutated (`cargo-mutants`).

## Test families

- **Unit tests** in `#[cfg(test)]` modules cover parsing, tree operations,
  configuration rules, post-processing, scheduling and other logic in
  isolation. Each rule has a test with a precise assertion.
- **Integration and e2e tests** in `tests/rust-e2e/` exercise the daemon through
  its CLI and observable outputs. The same suite can target either the Perl
  reference or the Rust implementation through `RPIMONITOR_E2E_SUT`.
- **Error and fault-injection tests** cover missing files, malformed input,
  include cycles, invalid configuration and I/O failures. They assert the
  localized error and the absence of unintended side effects.
- **Compatibility checks** use table-driven E2E cases on the same inputs and
  execution modes. Run Perl cases before implementing a rejection; use direct
  Rust pipeline tests before CLI integration, then run the shared suite against
  both SUTs. Include accepted-but-surprising and mode-dependent cases for
  implemented rules. Normalize values that legitimately vary with time,
  environment or versions explicitly; never ignore a difference without
  explanation. Link each preserved oddity to its `compatibility:` code comment
  and regression test.

## Coverage and mutation goals

The target for production Rust code is **100 % line/region/branch coverage**
and **100 % mutation coverage on eligible non-equivalent mutants**, with no
silent exclusions. Any exclusion needs a written reason and approval before
merge.

These strict gates are not yet wired into CI in this repository. Do not claim
a coverage or mutation threshold unless the measured command and result are
verified. When tooling is added, mutation testing runs in nightly/manual
campaigns, not by default during day-to-day development.

## Validation commands

For every change touching Rust code, run at minimum:

```sh
cargo fmt --check
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test -p rpimonitord
```

Run the e2e tests affected by the change against the Perl reference:

```sh
cargo test --manifest-path tests/rust-e2e/Cargo.toml --test <target>
```

For the Rust implementation under test, build the binary first and select the
Rust SUT:

```sh
cargo build -p rpimonitord
RPIMONITOR_E2E_SUT=rust cargo test --manifest-path tests/rust-e2e/Cargo.toml --test <target>
```

Website changes use the checks listed in [`AGENTS.md`](../AGENTS.md).

## Ticket validation report

Each completed ticket shows:

- what changed and why;
- the test commands run and their results;
- any limits or human decisions still expected;
- coverage and mutation counts when a campaign was run (nightly/manual or
  explicit request).
