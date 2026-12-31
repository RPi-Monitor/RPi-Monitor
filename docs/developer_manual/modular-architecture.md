# Modular architecture and Cargo features

RPi-Monitor is a **modular monolith** for embedded Linux. The Core and all
modules are compiled into the same `rpimonitord` binary; there is no dynamic
loading, extension ABI or runtime plugin discovery.

This chapter describes the target module boundaries and how Cargo features
select the compiled modules. The current implementation is documented in the
[Configuration](configuration.md) chapter; modules and Cargo features are
introduced incrementally as they are implemented. The full component roles,
runtime contracts and operating flows are described in the
[Target architecture](target-architecture.md) chapter.

## Module boundaries

The Core owns orchestration and collection: configuration loading and startup
compilation of the ordered KPI plan and `KpiId` lookup, scheduling, raw
collection with a read-only Raw cache used only to resolve `data.<name>`
dependencies, the Tokio runtime, the bus and Host API. It also hosts the daemon
process lifecycle: runtime logging and log rotation, signals and the PID file.
It contains no web, SNMP, RRD, alert or post-process business logic.

Each feature is implemented by a module with its own state and responsibilities.
Modules communicate through the typed bus and Host API rather than direct
calls, and they receive the runtime handle and shared context from the Core.

| Module | Cargo feature | Responsibility |
| --- | --- | --- |
| `daemon` | none (always compiled) | Configuration-only module (no runtime task): own the `daemon.*` namespace defaults, derived identity fields and validation of parameters such as `loglevel` and `logfile`; modules validate the `daemon.*` keys they consume |
| `postprocess` | none (always compiled) | Own the authoritative Raw state, carry-forward, DAG and previous-cycle snapshot; publish the final cycle snapshot |
| `status` | `status` | Keep the latest snapshot and render the JSON views |
| `alerts` | `alerts` | Evaluate alert rules and publish alert state |
| `rrd` | `rrd` | Create and update RRD files |
| `web` | `web` | Serve HTTP files and JSON/RRD endpoints |
| `snmp` | `snmp` | Serve the SNMP MIB/OID queries over the NDJSON Unix socket |

The `daemon` configuration module and the mandatory `postprocess` module are
always compiled and have no Cargo feature. The `daemon` configuration module
has no runtime task; the daemon process lifecycle (daemonize, signals, PID
file, runtime logging and rotation) remains in the Core and the binary. The
`rpimonitord-snmp` `pass_persist` shim is a separate binary built when the
`snmp` feature is enabled; it is the only process boundary.

A non-mandatory runtime module whose startup fails is logged and disabled while
the remaining modules and the Core keep running. The mandatory `postprocess`
module is not disabled on startup failure: its configuration or DAG validation
errors stop startup.

## Configuration ownership

A module owns the configuration namespace of its feature, including its
defaults, derived fields and strict validation rules. The always-compiled
`daemon` configuration module owns the `daemon.*` settings: defaults, derived
identity fields and validation of parameters such as `loglevel` and `logfile`.
Modules validate the `daemon.*` keys they consume; for example, `web` validates
`daemon.webroot`. The Core owns the always-compiled collection settings, and
the mandatory `postprocess` module owns post-process expression and DAG
validation.

Version 3 preserves the Perl configuration layout for compatibility: keys whose
names do not match their consuming module stay under `daemon.*` (for example
`daemon.webroot` is consumed by `web`). The `daemon` configuration module owns
their defaults, while each consuming module validates the `daemon.*` keys that
concern it. Redistributing these settings to their owning module namespaces is
planned for version 4.

The configuration layer loads the files into the configuration `Tree`, applies
the registered contributions and validates the effective configuration in a
fixed deterministic order: `core`, then the `daemon` configuration, then
`postprocess`, then enabled modules in registry order. Only keys owned by an
enabled module are interpreted. Unknown keys and namespaces remain opaque to
every checker.

Compile-time features and runtime legacy switches are independent:

- a Cargo feature decides whether a module and its configuration contribution
  are compiled into the binary;
- a legacy switch such as `-n`/`--noserver` or `-r`/`--readonly` decides which
  compiled modules start at runtime.

For example, a build with the `rrd` feature compiled still keeps the `rrd`
contribution registered when `--readonly` prevents the RRD module from
starting.

## Cargo features

Optional modules are gated by one Cargo feature each. All optional features are
enabled in the default build:

```toml
[features]
default = ["status", "alerts", "rrd", "web", "snmp"]
```

The `daemon` configuration module and the `postprocess` module have no feature
and are always compiled, including in the light build. A feature gates the
module code, its optional dependencies and its configuration contribution. The
light build is the same package built without the `snmp` feature:

```sh
cargo build -p rpimonitord --no-default-features --features "status alerts rrd web"
```

It ships no `snmp` module and no `rpimonitord-snmp` shim. The Core keeps the
fixed list of compiled module constructors; it does not load code at runtime.
Feature-specific `#[cfg]` conditions stay in the module registry and module
code, never in the generic configuration loader, resolver or checker.

### Disabled features

A disabled feature contributes nothing:

- its module code is not compiled;
- it contributes no defaults and no derived configuration fields;
- it contributes no validation rules or checker.

Keys for a disabled feature that are present in a configuration file remain
opaque in the configuration `Tree`. They are preserved, may appear in `-s`
output, and are neither removed, repaired nor validated. The `daemon`
configuration module and the `postprocess` module are always registered
because they have no feature.

## Incremental introduction

Modules are introduced one at a time. A new module may first live as an
internal Core module with an explicit registration before it is exposed as a
Cargo feature; its configuration namespace and defaults/validation ownership
must already follow the rules in this chapter. Its feature is added when the
module boundary is ready, without moving policy into the generic loader,
resolver or checker.

Each feature boundary is tested in both directions:

- the default build keeps all features enabled and preserves the strict
  compatibility rules;
- `--no-default-features` and per-feature builds verify that a disabled feature
  adds no defaults, derived fields or checker while preserving its configured
  keys as opaque data;
- enabled-feature tests cover each module's defaults and diagnostics, and
  registry-order tests verify deterministic stop-on-first-error behaviour.
