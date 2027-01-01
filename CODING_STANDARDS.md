# Coding standards

Non-negotiable rules for Rust source code in this repository. Validation
commands are defined in [`docs/testing-strategy.md`](docs/testing-strategy.md);
workflow rules are in [`AGENTS.md`](AGENTS.md).

## Rust quality

- **No `unwrap()` / `expect()` in production code.** Use `?`, explicit
  `Result` / `Option`, `match` / `if let`. `unwrap()` / `expect()` are allowed
  only in `#[cfg(test)]` code and the test harness under `tests/`.
- **Dedicated error type.** Use the module's or crate's error enum; the caller
  must be able to distinguish every error. Do not use `anyhow`. Adding a
  dependency requires explicit user approval.
- **Borrow before cloning.** Avoid unnecessary `.clone()`; justify any clone
  that is required.
- **Document public items.** Every public type, trait and function has
  rustdoc, with an `Examples` section when useful. See [Comments](#comments)
  for when doc comments may be omitted on self-explanatory items.
- **Strong typing.** Prefer newtypes and dedicated types over catch-all
  primitives when the type can enforce an invariant.

## Perl compatibility

- **The Perl implementation is the observable compatibility oracle.** Every
  candidate configuration rule requires a compatibility matrix row recording
  the rule, relevant execution mode, Perl observation, Rust decision and
  differential test link. Do not generalize mode-dependent behavior to every
  mode without evidence.
- **Do not add a rejection solely because a configuration looks malformed,
  is undocumented, or violates a cleaner rule.** If Perl accepts and uses it
  successfully, preserve its observable behavior. If Perl accepts it but the
  behavior is broken or usage-dependent, preserve acceptance and behavior by
  default. Any compatibility exception requires explicit user approval.
- **Preserve surprising compatible behavior instead of repairing it.** Do not
  normalize, compact, disable, or rewrite user configuration to make it more
  regular. Security fixes are separate explicit decisions, not configuration
  compatibility exceptions. Record diagnostic differences for inputs Perl
  cannot load in the compatibility matrix.

## Comments

- **Comments explain why, not what.** A comment should only be added when it
  explains something non-obvious that cannot be understood by reading the code
  alone — typically an invariant, a constraint from the legacy Perl behaviour
  or configuration format, or a subtle interaction between modules.
- **No restating the code.** Do not add comments that merely repeat what the
  adjacent code already says (e.g. `// set x to 1` before `x = 1;`).
- **Doc comments on self-explanatory items are optional.** Public items whose
  names fully convey their purpose (simple enum variants, getters) do not need
  doc comments; add them only when the purpose is not obvious from the name.
- **Invariant comments are kept.** Comments justifying `unreachable!()`,
  `debug_assert!`, or safety-critical assumptions must be preserved — they
  explain why a guard can be omitted.
- **Surprising Perl compatibility is documented in code.** Use a short
  `compatibility:` comment to record the observed Perl behavior and why the
  Rust code preserves it. Do not simplify or remove that behavior without a
  separate decision.

## Safety and linting

- **No dead code.** Dead code cannot be covered or validated; no
  `#[allow(dead_code)]` without explicit user approval.
- **Clippy clean.** `cargo clippy --workspace --all-targets --all-features -- -D warnings`
  must pass.
- **Formatting.** `cargo fmt --check` must pass.
- **Safe Rust.** The `rpimonitord` crate forbids `unsafe`
  (`#![forbid(unsafe_code)]`); keep it that way unless an ADR approves an
  exception.

## Guards and invariants

Prefer documented invariants or `debug_assert!` over runtime guards for states
that are provably unreachable in production. Keep runtime guards for caller
inputs (public API) and for genuinely possible states. Do not add defensive
branches that cannot be reached and cannot be tested.

## Tests

- Every new logic or domain function in `crates/` has unit tests in a
  `#[cfg(test)]` module.
- Keep code modular and decoupled so it can be tested and mutated
  (`cargo-mutants`).
- Test behavior through public interfaces where possible; tests should not
  depend on implementation details.
