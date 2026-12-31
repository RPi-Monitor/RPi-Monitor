# Modules own their configuration namespaces

Today `loader::resolve` centralises the defaults for `daemon`, `snmpagent`
and `web`, and there is no strict checker. As modules and their Cargo features
arrive, keeping feature policy in the generic loader, resolver or checker
would couple the Core to every feature and make the fate of keys belonging to
disabled features ambiguous.

## Decision

Each configuration owner owns the namespace of its feature and contributes one
`ConfigContribution` implementation. The generic configuration layer defines
the `ConfigContribution` trait, the shared `Tree` and `ResolveContext`, the
diagnostic types and the checker runner; it contains no feature-specific rule.
A contribution applies its defaults and derived fields purely, then validates
its owned rules read-only. Only the effective configuration is validated
(CLI > files/includes > defaults); validation returns the first diagnostic in
deterministic order and performs no I/O, printing, logging, mutation or file
creation.

The registry is an explicit static slice built in the composition root
(`src/modules/mod.rs`). The fixed order is:

1. `core` (always compiled);
2. `daemon` configuration (always compiled);
3. `postprocess` (always compiled);
4. enabled feature contributions in the order listed by the module registry.

`#[cfg(feature = "...")]` stays in the module registry and module code, never in
the generic loader, resolver or checker. No `inventory`/`linkme` or runtime
registration is used. The `daemon` configuration module is a configuration
contribution only: it has no `Module` implementation and no runtime task; the
daemon process lifecycle remains in the Core and the binary.

Ownership is split as follows:

- the Core owns the always-compiled collection settings: `static.N`/`dynamic.N`
  entry shape, `name` syntax and global uniqueness, `regexp`, `interval`,
  dynamic interval default and `maxinterval`, legacy tolerance for
  absent/empty `source`/`regexp`/`default`, and root `version`;
- the `daemon` configuration module owns `daemon.*` defaults, derived identity
  fields (`uid`/`gid`) and common format, type and range validation of daemon
  parameters such as `loglevel` and `logfile`;
- each feature module owns its feature namespace (`web.*`, `snmpagent.*`,
  per-metric `rrd`/`min`/`max`, `alert.*`, ...);
- the mandatory `postprocess` module owns post-process expression syntax,
  missing KPI references and dependency cycle validation.

When a key is consumed by several modules (for example `daemon.webroot` is used
by `web` and `status`, `daemon.datastore` by `rrd` and `web`, and
`daemon.readonly` by `rrd`, `status` and `web`), the key's namespace owner owns
its defaults, derived fields and common value validation. Each consuming module
contributes only its usage-specific validation rules. The rules from all
consumers coexist in the deterministic registry order, and validation stops at
the first error. No two contributions write defaults or derived fields for the
same key. The current v3 placement of keys under `daemon.*` is preserved; this
ADR does not move keys between namespaces.

A feature that is not compiled contributes nothing: no module code, no defaults,
no derived fields and no checker. Keys in a configuration file for a disabled
feature remain opaque in the configuration `Tree`; they are preserved, may
appear in `-s` output, and are neither removed, repaired nor validated. Unknown
keys and namespaces remain opaque to every checker. A compiled feature keeps
its contribution registered even when a runtime switch (`-n`/`--noserver`,
`-r`/`--readonly`) prevents its module from starting.

## Consequences

- Modules can be introduced incrementally without moving policy into the Core,
  and feature boundaries can be tested in both directions (default build and
  `--no-default-features`/per-feature builds).
- The registry order and ownership table must remain explicit and tested:
  defaults, diagnostics and deterministic stop-on-first-error behaviour.
- A contribution may read other `Tree` sections to build its derived fields
  (for example the `rrd` index from `static`/`dynamic` KPIs), but must not rely
  on defaults from another optional feature having run.
- Shared keys require coordinated validation tests so consumers do not
  duplicate or conflict on common rules.

## Rejected alternatives

- Centralise defaults and validation in the loader, resolver or checker with
  feature conditionals in the generic code: this couples the generic
  configuration layer to every feature and risks repairing or validating keys
  of disabled features.
- Auto-discover contributions (`inventory`/`linkme`) or register them at
  runtime: this hides the ordering and conflicts with the fixed list of
  compiled modules and the absence of runtime loading.
