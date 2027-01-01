# Target architecture — Rust port of RPi-Monitor

## 1. Objective

RPi-Monitor is rewritten in Rust as a **modular monolith** for embedded Linux,
while preserving the observable behaviour of the current implementation. The
Core orchestrates and collects; Cargo features enable the modules that
implement the application. Each module implements a `Module` trait and runs
as an async task on the shared Tokio runtime.

## 2. Architecture principles

These rules directly guide development:

| #   | Principle                                          | Concrete application                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| --- | -------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| P1  | **The Core only orchestrates and collects**        | Config loading and startup compilation (ordered KPI plan and `KpiId` lookup), scheduling, collection, regex extraction, and module startup; the Core keeps a read-only Raw cache only to resolve `data.<name>` dependencies during collection. No authoritative Raw state, post-process DAG, history, RRD, alert, web, SNMP, or NDJSON socket logic in the Core. |
| P2  | **One collection pass, one raw hand-off, one published cycle snapshot** | Only sources due this tick are collected, in parallel with per-source timeouts; a source referencing `data.<name>` waits for the metrics it reads and resolves them through the Core's read-only Raw cache. Results are restored to configuration order and submitted once per cycle to the mandatory `postprocess` module through a bounded FIFO. `postprocess` updates its authoritative Raw state, evaluates the DAG and publishes the complete final snapshot as `DataCollected(Arc<CycleSnapshot>)`. |
| P3  | **The cycle snapshot is the only shared data**     | Each cycle publishes one immutable `DataCollected(Arc<CycleSnapshot>)` holding every KPI's PostProcessed value — after carry-forward and DAG evaluation — ordered by `KpiId` (all `static` then all `dynamic`, each in configuration order), plus timestamp, validity and numeric interpretation. Downstream modules consume the PostProcessed value as the KPI value; Raw values are not in the snapshot. State is owned where it is used: `postprocess` owns the authoritative Raw state, carry-forward, the DAG and one previous-cycle snapshot for `n-1`, `alerts` owns alert state, `status` and `snmp` keep the latest snapshot, and RRD files are read directly from the datastore on the blocking pool. The Core keeps only its read-only Raw cache for `data.<name>` dependencies: no authoritative Raw state, no history, no per-module views. |
| P4  | **Communication over the bus, never direct calls** | A typed request + `oneshot` reply travels on the bus directly between modules (e.g. `web` → `status`), **without going through the Core**. The Core does not route business requests.                                                                                                                                                                                                                                                                                                                            |
| P5  | **One Tokio runtime for Core and modules**         | The Core owns a single Tokio `multi_thread` runtime; scheduling, collection, module tasks, HTTP/SNMP servers and the bus are async tasks on it. Modules receive the runtime `Handle` and typed `ModuleContext` from the Host API, create no runtime of their own, and expose async trait methods returning boxed futures. Blocking disk/RRD I/O and heavy serialization run on the blocking pool (`spawn_blocking`), never on runtime workers. Shutdown cancels and joins module tasks before the process exits. |
| P6  | **Process boundaries only when justified**         | `web` and `snmp` are in-process and talk to other modules through the bus/Host API. Only the `pass_persist` shim `rpimonitord-snmp` is external (launched by `snmpd`): it is a client of the NDJSON Unix socket served by `snmp`.                                                                                                                                                                                                                                                                                |
| P7  | **Single configuration source**                    | Existing `*.conf` files, no migration. Each module owns its namespace (`web.*`, etc.) and contributes its defaults, derived fields and strict checks for its owned keys (`snmpagent.*`, `web.*`, per-metric `rrd`, `min`, `max`). The always-compiled `daemon` configuration contribution owns `daemon.*` defaults and derived fields; modules validate the `daemon.*` keys they consume. Only always-compiled core collection settings live in the Core. A feature that is not compiled contributes nothing and leaves configured keys opaque.                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| P8  | **Bounded per-module snapshot FIFOs**               | Each consumer module has a bounded FIFO for final `CycleSnapshot` messages published by `postprocess`. The publisher never waits: if a FIFO is full, it drops the new snapshot for that module and leaves already queued snapshots to drain in order. The Core → `postprocess` Raw-value path uses the same bounded drop-new FIFO semantics: a full input FIFO rejects the new Raw input, publishes no final snapshot for that tick, and logs the drop. Dropped snapshots are not reconstructed. Every drop is logged with repeated identical messages summarized as `last log repeated x time`. A global capacity has a default and can be overridden per module. Typed request/reply traffic and alert events use separate bus paths. All modules subscribe before the first collection cycle and receive the first snapshot. |
| P9  | **Observable compatibility**                       | The contract is the `tests/rust-e2e` black-box suite (run against either implementation through a SUT selector) plus a golden corpus captured from the Perl version. Legacy postprocess syntax and the documented expressions used by shipped configurations remain compatible; new syntax is additive only. Unsupported expressions fail loudly at load time with file and line.                                                                                                                                                                                                                                                                                                                                                |
| P10 | **Compiled-in modules, failure containment**       | No dynamic loading and no extension ABI. A compiled-in module whose startup fails is logged and disabled. The mandatory `postprocess` module is always compiled and active; its configuration/DAG validation failures stop startup instead of disabling it. The release profile sets `panic = "abort"`: a panic or crash aborts the process. A service manager may restart it, but systemd is not required for normal daemon operation.                                                                                                                                                                                                                                                                     |
| P11 | **Isolated collection critical path**              | The collection task only collects, restores configuration order, resolves `data.<name>` dependencies through the read-only Raw cache, and hands the collected Raw values to `postprocess`. No disk/RRD I/O, JSON serialization, DAG evaluation, or module wait inside it; blocking work is sent to the blocking pool. Handing Raw values to `postprocess` and publishing final snapshots are non-blocking; modules run as independent async tasks. |
| P12 | **Self-contained runtime**                         | Collection, web, storage, logging and log rotation work without external runtime services. Logging and rotation are handled by the application; systemd is optional supervision. SNMP is an optional integration with `snmpd`. Build-time Rust crates are allowed.                                                                                                                                                                                                                                                 |

## 3. Overview

![Target architecture](images/architecture.drawio.png)

### Component roles

| Component          | Responsibilities                                                                                                                                                                                                                                                                                                                                                                                 |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `Core`             | Owns the single Tokio `multi_thread` runtime; parses config and compiles its ordered KPI plan and `KpiId` lookup at startup, schedules and collects Raw values, keeps a read-only Raw cache only to resolve `data.<name>` dependencies during collection, hands collected Raw values to `postprocess`, instantiates the compiled modules and spawns their tasks, provides the bus and Host API, owns file logging and log rotation, and handles signals and the PID file. Holds no authoritative Raw state, no post-process DAG, no history and never handles HTTP/SNMP requests. |
| `postprocess`      | Mandatory async module between the Core and the bus: builds and validates the post-process DAG at startup from the configured `static`/`dynamic` `postprocess` expressions, resolving KPI references through the Core's `KpiId` table; owns the authoritative Raw state (carry-forward) and one previous-cycle snapshot for `n-1`; evaluates Raw and PostProcessed values on every raw input in topological order, and publishes the complete `CycleSnapshot` on the bus. Evaluates expressions natively in Rust; unsupported expressions fail at load. |
| `Tokio bus`        | Delivers final cycle snapshots from `postprocess` through a bounded FIFO per consumer module, and carries separate typed requests/replies and alert events between modules. The Core → `postprocess` Raw-value path is a dedicated bounded FIFO with the same drop-new semantics. |
| `rrd`              | Async task: creates and updates RRD files via `rrrdb` on the blocking pool; writes every configured RRD metric on every snapshot (`value` or `U`), as the Perl version does.                                                                                                                                                                                                                     |
| `alerts`           | Async task: evaluates rules on every snapshot against current values, holds the state machine (`alertstate`, `currentalertdate`, `maxalertduration`, `lastsendalertdate`, `resendperiod`, `currentcanceldate`, `cancelvalidation`), emits `AlertRaised`/`AlertCleared`/`AlertResent`, and publishes its full alert state on change so `status` can render the `alert` section of `dynamic.json`. |
| `status`           | Async task: read-only JSON rendering; keeps the latest snapshot from the bus, merges the alert state published by `alerts`, builds `static`, `dynamic`, `all`, `menu`, ... (heavy rendering/files on the blocking pool), answers JSON bus requests, and writes files in `--noserver` unless `--readonly`.                                                                                        |
| `web`              | Async HTTP server in the main process: listens on port 8888, serves static files and JSON/RRD endpoints (file reads on the blocking pool); talks over the async bus/Host API.                                                                                                                                                                                                                    |
| `snmp`             | In-process async task: MIB/OID tree logic + async NDJSON Unix socket server; keeps the latest snapshot from the bus and answers OID queries from it.                                                                                                                                                                                                                                             |
| `rpimonitord-snmp` | `pass_persist` shim launched by `snmpd`; NDJSON client of the `snmp` Unix socket (only process boundary).                                                                                                                                                                                                                                                                                        |

The daemon process lifecycle (daemonize, signals, PID file, file logging and log
rotation) belongs to the Core and the binary; `daemon` is not a runtime module.

The Core has no history, no authoritative Raw state and no post-process state:
it collects the Raw values produced by due sources, keeps a read-only Raw cache
only to resolve `data.<name>` dependencies during collection, and hands the
collected Raw values to `postprocess`. State is owned where it is used:
`postprocess` owns the authoritative Raw state, carry-forward, the DAG and one
previous-cycle snapshot for `n-1`, `rrd` persists history in RRD files,
`alerts` keeps alert state, `status` and `snmp` keep the latest snapshot
received on the bus to answer on-demand requests, and `web` reads static/RRD
files from disk (via the blocking pool) and queries modules over the bus.
Without `status`, collection, post-processing, RRD and alerts keep working;
only JSON export is unavailable, and `web` answers 503 on JSON endpoints.

### Cycle snapshot

`CycleSnapshot` is an immutable, flat, typed snapshot of **every** KPI for one
Collection cycle, ordered by `KpiId` (all `static` KPIs first, then all
`dynamic` KPIs, each in configuration order). Each entry carries the
**PostProcessed** value (the DAG result, or the Raw value unchanged when no
formula is configured), plus the numeric interpretation when the PostProcessed
value is numeric, the last collection timestamp, and validity. A published
snapshot is immutable and shared as `Arc<CycleSnapshot>`: readers do not lock
collection and do not copy KPI data. The snapshot contains only KPI runtime
data; it holds no configuration keys, source locations, Raw values or `n-1`.
Downstream modules consume the PostProcessed value as the KPI value. Static
metrics are collected once at startup and carried in every snapshot; dynamic
metrics are refreshed only on their own interval. Every consumer therefore sees
every metric on every tick, which is what RRD updates, alert evaluation and the
JSON/SNMP views rely on.

### Post-process module and DAG

`postprocess` is a mandatory, compiled-in async module located between the Core
and the bus. It has no Cargo feature and no legacy disable switch. At startup
(and during `--check-config`), it builds a DAG from the configured
`static`/`dynamic` KPI `postprocess` expressions:

- Each configured KPI produces a Raw value and a PostProcessed value. Without a
  formula, the PostProcessed value is the Raw value unchanged.
- Nodes come from the legacy `static`/`dynamic` configuration; there is no new
  namespace. KPI references resolve through the Core's `KpiId` table at
  startup, and references to other KPIs add edges.
- Inside a KPI formula, `$1` is its own current Raw capture. The additive syntax
  `raw.<kpi>` and `postprocessed.<kpi>` references the current-cycle values of
  another configured KPI; `raw.<kpi>@n-1` and `postprocessed.<kpi>@n-1`
  reference the previous published cycle. Bare KPI names are not accepted. The
  legacy forms `$this->{'static'}->{'<kpi>'}` and
  `$this->{'dynamic'}->{'<kpi>'}` remain valid as aliases of
  `postprocessed.<kpi>`.
- `postprocessed.<self>` in the current cycle is a dependency cycle and is
  rejected; `raw.<self>` and `postprocessed.<self>@n-1` are allowed.
- The supported legacy expression subset includes arithmetic, `%`, comparisons,
  ternary, `&&`/`||`, `!`, `int`, `sprintf`, `strftime`, `localtime`, and the
  `encode_entities`/`Encode` form used by shipped templates. Any missing key,
  syntax error, cycle, or expression outside the supported subset is a
  configuration error reported with file and line by startup and by
  `--check-config`.
- Expressions are parsed and evaluated natively in Rust; v1 has no runtime Perl
  dependency. An optional Perl-compatibility mode is deferred and will be
  rediscussed just before this module is implemented.

On each raw input received:

1. Sources not due this cycle (or static KPIs already collected) carry their last
   known Raw value forward with its original collection timestamp; the DAG is
   still recomputed.
2. If a due source's extraction fails and `default` is configured, the KPI's
   PostProcessed value is `default` without applying the formula (legacy
   behaviour) and its Raw is absent for that cycle. Without `default`, the last
   known Raw is carried forward and the DAG is recomputed; if no Raw was ever
   known, the KPI is invalid.
3. The whole DAG is evaluated in topological order from the complete current
   Raw set each cycle (no incremental dirty-node evaluation). A runtime
   evaluation error (division by zero, non-numeric arithmetic operand,
   undefined `n-1` on the first cycle, invalid dependency) makes that node
   invalid for the cycle and propagates invalidity to its dependents;
   independent nodes still compute. Errors are logged with repeated messages
   summarized, and the daemon keeps running.
4. `n-1` is the value in the previous published cycle's snapshot after
   carry-forward. The module retains only one previous-cycle snapshot; there is
   no `n-k` history. On the first cycle, `n-1` is undefined.
5. The final `CycleSnapshot` carries the PostProcessed value of every KPI.
   Raw values remain internal to `postprocess` and are not published.

Backpressure follows P8: the Core submits collected Raw values through a
dedicated bounded FIFO without waiting; if it is full, the new raw input is
dropped and logged, and no final snapshot is published for that tick. The
`postprocess` task publishes the final snapshot non-blockingly into each
consumer module's FIFO.

## 4. Operating flows

### Daemon startup

```text
1. Parse CLI and load configuration (+ includes, CLI overrides, daemon.user/group)
2. Apply documented defaults and derived fields, strictly validate the effective configuration and build/validate the post-process DAG; any configuration error stops startup before modules run
3. Instantiate the compiled modules selected by the legacy switches (including the mandatory postprocess module), subscribe consumers to the bus and spawn their async tasks
4. Collect static metrics once, run the first dynamic cycle: Core hands the collected Raw values to postprocess, which updates its Raw state, evaluates the DAG and publishes the first final snapshot
5. Start web (:8888 HTTP) and, when included, snmp (NDJSON Unix socket) listeners
6. Start the scheduler loop
```

The daemon keeps the privileges it is started with: `daemon.user`/
`daemon.group` are parsed and ignored (see §6).

### Collection cycle

```text
tick
  └─ sources due this tick, parallel (per-source timeout),
     dependency-ordered on data.<name> references
       └─ regex extraction into Raw values
            └─ collected Raw values → bounded FIFO → postprocess
                 └─ update Raw state, evaluate DAG (Raw + PostProcessed, carry-forward, n-1)
                      └─ publish DataCollected(Arc<CycleSnapshot>) on bus (PostProcessed only)
                           ├─ rrd    : writes every configured metric, value or U (blocking pool)
                           ├─ alerts : evaluates rules on current values, emits alert events
                           ├─ status : replaces its snapshot, merges alert state, regenerates JSON
                           └─ snmp   : replaces its snapshot for OID queries
```

Sources that reference `data.<name>` are ordered after the metrics they read
(configuration order is the tie-breaker); only independent sources run in
parallel. This preserves the legacy expansion behaviour without any dependency
declaration in the configuration. Collection ordering is separate from the
post-process DAG: inter-KPI references inside `postprocess` expressions are
resolved and topologically sorted by the DAG built at startup.

### Web request

```text
browser
  → HTTP :8888 → web (async task, inside rpimonitord)
      ├─ static file / RRD → direct datastore read (empty.rrd fallback)
      ├─ /dynamic.json → direct bus request → status (latest snapshot + alert state)
      └─ /stat/cpu.rrd → RRD file from datastore, bypassing the Core
      ← response → web → browser
   The Core is never on an HTTP request path.
```

### SNMP request

```text
snmpd → rpimonitord-snmp (external pass_persist shim)
  → NDJSON Unix socket → snmp (async task inside rpimonitord)
  → latest snapshot + MIB/OID logic
  → NDJSON response → PING / GET / NEXT
```

### Shutdown

```text
signal → stop collection → close listeners, cancel and join module tasks (timeout)
       → module shutdown futures → process exit
```

## 5. Module contract

### Configuration validation and defaults

- `--check-config` validates the complete configuration, including the
  post-process DAG, and exits without starting modules, opening listeners, or
  creating datastore/webroot files. It returns a non-zero status for invalid
  configuration and prints diagnostics.
- `-s` / `--show` prints the full effective configuration as canonical JSON,
  including values supplied by defaults.
- During normal startup, the configuration pipeline applies the documented
  defaults and derived fields contributed by enabled features in place to the
  configuration `Tree`. Once resolved, a defaulted value and an explicitly
  configured value are indistinguishable in the tree; no resolution report or
  correction log is produced. Any configuration error — structural, semantic
  or in a KPI entry — stops startup; invalid configuration is never repaired
  or automatically disabled. Missing external KPI source files or programs are
  not configuration errors, and legacy tolerance for absent or empty
  `source`, `regexp` and `default` is preserved.
- The loader reports lexical and structural configuration errors it can detect
  while reading files, with their source location. Semantic constraints, such
  as an out-of-range port, are checked by the strict checker using the
  registered feature contributions (see
  [Feature-owned configuration contributions](#feature-owned-configuration-contributions));
  runtime-only failures, such as a module failing to bind its listener or
  create its socket, follow module failure containment.
- An invalid or unsupported `postprocess` expression, a missing referenced key,
  or a dependency cycle is a configuration error: report the source file and
  line and fail startup. Legacy postprocess syntax and the documented
  expressions used by shipped configurations remain supported; the new
  `raw.`/`postprocessed.`/`@n-1` syntax is additive. Structural file read or
  parse errors also fail startup.

### Feature-owned configuration contributions

**Status:** partially implemented. The generic `ConfigContribution` contract,
`ConfigRegistry` and structured diagnostic types live in
`config/contribution.rs`, and existing defaults and derived fields are applied
by owner contributions in `modules/` in the fixed order `core`, `daemon`
configuration, `postprocess`, `status`, `snmp` and `rrd` (see
[Configuration](configuration.md)). All contributions are still compiled
unconditionally, validation is not yet wired into `--check-config`, and there
is no `config::check` module.

Cargo features are the compile-time boundary for modules and for their
configuration support. Every feature is enabled in the default build; a custom
build may disable one. A disabled feature's code is not compiled and its
configuration contribution is not registered: the daemon adds no defaults or
derived fields for that feature and runs no checker for its keys. Keys for a
disabled feature that are present in a configuration file remain opaque in the
configuration `Tree`: they are preserved, may appear in `-s` output, and are
neither removed, repaired nor validated. Unknown keys and namespaces remain
opaque to every checker. The mandatory `postprocess` module has no feature, so
its contribution is always registered.

Ownership of configuration rules follows the module boundary:

| Owner | Owned defaults, derived fields and validation |
| --- | --- |
| Core (always compiled) | Dynamic interval default and `maxinterval`; `static.N`/`dynamic.N` entry shape, `name` syntax and global uniqueness, `regexp`, `interval`, legacy tolerance for absent/empty `source`/`regexp`/`default`, and root `version`. |
| `daemon` configuration (always compiled, no feature) | `daemon.*` defaults, derived identity fields (`uid`/`gid`) and validation of daemon parameters such as `loglevel` and `logfile`. Modules validate the `daemon.*` keys they consume; for example, `web` validates `daemon.webroot`. |
| `status` | `web.*`: `web.page` defaults, derived `web.menu` and content containers, and validation of `web.*` rules. |
| `snmp` | `snmpagent.*` defaults and validation. |
| `rrd` | Derived root `rrd` index and validation of per-entry `rrd`, `min` and `max` attributes. |
| `alerts` | `alert.*` defaults and validation when the alerts module lands. |
| `postprocess` (no feature) | `postprocess` expression syntax, missing KPI references and dependency cycle validation. |

The `daemon` configuration module is a `ConfigContribution` only: it has no
`Module` implementation and no runtime task. The daemon process lifecycle
remains in the Core and the binary.

Each configuration owner contributes one `ConfigContribution` implementation;
feature-gated owners register theirs only when the feature is compiled. The
generic configuration layer defines the trait, the shared `Tree` and
`ResolveContext` types, the diagnostic types and the checker runner:

```rust
pub trait ConfigContribution: Send + Sync {
    fn name(&self) -> &'static str;
    fn apply_defaults(&self, tree: &mut Tree, context: &ResolveContext);
    fn validate(&self, tree: &Tree) -> Result<(), Diagnostic> {
        Ok(())
    }
}
```

- `apply_defaults` is pure (no I/O) and mutates only the fields owned by the
  contribution and the derived fields it owns. It may read other sections of
  the `Tree`: the `rrd` contribution builds the root `rrd` index from the
  `static`/`dynamic` KPI entries. A contribution must not rely on another
  optional feature's defaults having run.
- `validate` is read-only and returns the first diagnostic for its owned rules.
  It performs no printing, logging, mutation, file creation or process exit.
  Structural and loader errors are converted to the same `Diagnostic` type and
  stop the flow before feature checkers run.
- The `config` module owns a `ConfigRegistry` holding a static slice of
  contributions. The composition root in `src/modules/mod.rs` builds the list
  explicitly: the always-compiled `core` contribution, the always-compiled
  `daemon` configuration contribution, the always-compiled `postprocess`
  contribution, then each enabled feature's contribution under
  `#[cfg(feature = "...")]`. `main` passes the registry to resolution, `-s`,
  `--check-config` and startup. No `inventory`/`linkme` or runtime registration
  is used, and `config` never depends on module code.
- Contributions run in the fixed registry order: `core`, `daemon`
  configuration, `postprocess`, then enabled features in the order listed by
  the module registry. Resolution applies defaults in that order; validation
  checks in that order and stops at the first error. The order is deterministic
  and independent of key insertion order in configuration files.
- Compile-time features and runtime legacy switches are independent. `-n`/
  `--noserver` or `-r`/`--readonly` select which compiled modules start; the
  `web` and `rrd` contributions remain registered whenever their features are
  compiled.

The configuration flow is:

1. `loader::load_files` reads files and includes, producing a `Tree` or a
   localized structural error. The exact legacy text for a primary
   configuration open failure is preserved.
2. Command-line overrides are applied with `CommandLine` provenance.
   Precedence is CLI > configuration files/includes > documented defaults; only
   the effective configuration is validated, so a CLI option can mask an
   invalid value in a file.
3. Resolution applies defaults and derived fields from the registry
   contributions in registry order.
4. The strict checker runs the always-compiled contributions (`core`,
   `daemon` configuration, `postprocess`) and the enabled feature contributions
   in registry order, stopping on the first error.
5. `--check-config`, `-s` and normal startup share this pipeline. They reject
   invalid configuration without repair or runtime side effects; callers map a
   failing verdict to exit code `1`.

Every checker returns a structured `Diagnostic` with severity, a stable
code/category, a message and a location. The location is
`DiagnosticLocation::File(Loc)` for a file value or
`DiagnosticLocation::CommandLine` for a CLI override; the separate text
formatter renders `path:line: error: message` or
`command line: error: message`. A validated setting without a file origin is
reported as a command-line value; defaults are valid by construction.

The feature boundary is tested in both directions:

- the default build keeps all features enabled and preserves the strict
  compatibility rules above;
- `--no-default-features` and per-feature builds verify that a disabled feature
  adds no defaults, derived fields or checker, while preserving its configured
  keys as opaque data;
- enabled-feature tests cover each contribution's defaults and diagnostics,
  and registry-order tests verify deterministic stop-on-first-error behaviour.

Feature-specific `#[cfg]` conditions stay at module registration and in module
code, never inside the generic loader, resolver or checker algorithms.

### Lifecycle

Modules are compiled in and instantiated only at startup. Most modules are
enabled by a Cargo feature; the mandatory `postprocess` module has no feature
and is always compiled. The `daemon` configuration module is not a runtime
module: it has no lifecycle entry and its contribution is always registered.
The legacy switches select which compiled modules start at runtime, with no new
configuration keys:

| Module        | Cargo feature | Started when                                                                                      |
| ------------- | ------------- | ------------------------------------------------------------------------------------------------- |
| `postprocess` | none (always compiled) | always, mandatory; its startup/DAG validation failures stop startup                      |
| `status`      | `status`      | always                                                                                            |
| `alerts`      | `alerts`      | always                                                                                            |
| `rrd`         | `rrd`         | unless `-r`/`--readonly` or `daemon.readonly`                                                     |
| `web`         | `web`         | unless `-n`/`--noserver` or `daemon.noserver`                                                     |
| `snmp`        | `snmp`        | always when compiled (absent in the light build; serves the NDJSON socket for `rpimonitord-snmp`) |

Two daemon binaries are shipped from the same sources: the full daemon with all
modules, and a light daemon built without the `snmp` feature (no NDJSON
socket, no `-m`/`--mib`, and the `rpimonitord-snmp` shim is not built). The
mandatory `postprocess` module is present in both builds. A non-mandatory
module whose startup fails (port already bound, datastore not writable, socket
creation, ...) is logged and disabled; the remaining modules and the daemon
keep running.

### Rust module interface

- A runtime module is a Rust type in its own directory under `src/modules/`,
  implementing the `Module` trait from the shared `api` module (`src/api/`);
  the trait, `ModuleContext`, bus messages and errors live there. A module's
  code and its optional dependencies are only compiled when its Cargo feature
  is enabled; `postprocess` is the exception, always compiled and started. The
  `daemon` configuration module is a `ConfigContribution` only and does not
  implement `Module`.
- The Core holds the fixed list of module constructors and instantiates, at
  startup, those selected by the legacy switches. Everything is compiled into
  `rpimonitord` with the same toolchain and lockfile: no extension ABI and no
  version or fingerprint check.
- `postprocess` follows the same `Module`/async task contract, but receives
  collected Raw values from the Core through a dedicated bounded FIFO and is
  the producer of the final `CycleSnapshot` on the bus.
- Async trait methods return boxed futures (`BoxFuture`); the Core receives the
  runtime `Handle`, bus endpoints and cancellation token through
  `ModuleContext`, and spawns/tracks the tasks. Modules create no runtime and
  no OS thread of their own.
- Blocking calls are forbidden on runtime workers: RRD/file I/O and heavy
  serialization must use `spawn_blocking` (or async I/O). Bounded queues and
  overflow follow P8.
- Shutdown cancels the module tasks, awaits completion (timeout), then drops
  the module; the process exits next.
- Panics are not recovered; the release profile uses `panic = "abort"`, so a
  panic in any module task aborts the process. A service manager may restart it
  (P10), but is not needed to run the daemon normally.

### Host API

The Core provides only: logs, typed config/attributes, the Tokio runtime
`Handle`, async bus access for event publication and typed requests/replies
between modules, cancellation tokens, and submission of asynchronous work
(alert commands, etc.). All types come from `api`. The Core relays no
business requests, owns no history, keeps no authoritative Raw state, and
keeps only a read-only Raw cache used to resolve `data.<name>` dependencies
during collection; `postprocess` owns the Raw state, the DAG and previous-cycle
snapshot, and modules keep their own local views of the snapshots they receive.

### Bus semantics

- Each consumer module receives final snapshots from its own bounded FIFO; the
  publisher is `postprocess`. Sends are non-blocking; when a FIFO is full, the
  new snapshot is rejected for that module and older queued snapshots remain in
  place. The queue drains in FIFO order. Drops are logged with repeated
  identical messages summarized. Queue capacity has a global default and
  per-module overrides.
- The Core → `postprocess` Raw-value FIFO follows the same bounded drop-new
  semantics: when full, the new raw input is rejected, no final snapshot is
  published for that tick, and the drop is logged.
- Alert events and typed request/reply messages use separate bus paths; a full
  request queue or an expired deadline returns the existing typed error.
- A request carries a deadline (default `daemon.timeout`, the legacy KPI read
  timeout). If the peer is absent, its queue is full or the deadline expires,
  the caller gets a typed error and degrades without blocking: HTTP answers
  `503` on the affected endpoint, `snmp` answers from its last snapshot,
  and the failure is logged.
- Consumer modules subscribe before the first final snapshot. On shutdown the
  host stops accepting requests, closes the bus, cancels module tasks, waits for
  them with a timeout, then exits.

## 6. Compatibility and known constraints

Must preserve: configuration file syntax and index order (first-appearance
numbering), CLI options and exit codes, `-h`, HTTP routes and JSON documents
(parsed content, not key order), RRD schema (5 RRA, `GAUGE`, `COUNTER`,
`DERIVE`, heartbeat 600, `U`), alerts, MIB/OIDs, `pass_persist`, signals and
PID file. JSON object key order (including the `-s` configuration dump) is not
part of the contract: Perl's `JSON` emits hash order, which is randomized per
process, and consumers/tests compare parsed structures. The configuration
dumper enables `serde_json`'s `preserve_order` feature only to keep its output
stable and readable. Array order (configuration order, paths) is significant.

Points to address during development:

- `rrrdb` (separate crate and repository, consumed as a pinned dependency) v1
  accepts only `GAUGE` and `DERIVE`; add `COUNTER` and test it differentially
  against `rrdtool`.
- The `tests/rust-e2e` harness currently exercises only the Perl script:
  `binary_path()` and `Command::new("perl")` are hardcoded in
  `tests/rust-e2e/src/lib.rs`. Give it a SUT selector so the same cases run
  against the Rust binary. No golden corpus is checked in yet: capture one from
  the Perl version (JSON documents, `-s`, RRD files, HTTP responses, MIB)
  before the switchover.
- **Legacy CLI and no-op keys (decided for v1).** `-m`/`--mib` loads the
  configuration, prints the MIB to stdout and exits 0 without starting modules
  or the runtime (unavailable in the light build, which has no `snmp` feature);
  `-s`/`--show` prints the configuration and exits 0.
  `-r`/`--readonly` (or `daemon.readonly`) skips `rrd` and the JSON files
  written to `webroot`, leaving `/static.json`, `/dynamic.json` and SNMP
  available; `-n`/`--noserver` skips `web`. `daemon.sharedmemkey` is
  parsed and ignored with a startup warning: the in-process bus replaces
  `IPC::ShareLite` shared memory.
- **`postprocess` compatibility (decided for v1).** Legacy syntax and the
  documented expressions used by shipped configurations remain valid; the new
  `raw.<kpi>`, `postprocessed.<kpi>` and `@n-1` syntax is additive. The
  supported legacy subset is evaluated natively in Rust, with no runtime Perl
  dependency; unsupported expressions fail loudly at load time with file and
  line. An optional Perl-compatibility mode is deferred and will be
  rediscussed just before the `postprocess` module is implemented.
- Modules are compiled in at build time: there is no extension ABI and no
  loadable third-party extension mechanism in v1. A third-party extension
  mechanism would be a separate decision (and its GPLv3 licensing policy).
- **Privileges (decided for v1).** The daemon keeps the privileges it is started
  with and does not drop to `daemon.user`/`daemon.group`; those keys are parsed
  and ignored with a startup warning. Because `web` runs in the main process,
  the HTTP server no longer gets the UID/GID drop the Perl version applied in
  its forked server process, so a path-traversal defect in `web` would
  expose files with the daemon's privileges. This is accepted to keep one
  process and one runtime: `web` must canonicalize every path and serve only
  from an allow-list. If privilege separation becomes mandatory, the HTTP
  server moves to a separate process connected through the bus bridge.
- **Failure domain.** Core and modules share one process: a panic (abort) or a
  crash stops collection, RRD and HTTP together. The Perl version's internal
  parent/child respawn and its "respawning too fast" guard are not required for
  normal operation. An optional service manager may supervise restart after a
  crash. The PID file keeps its legacy format.
- `snmp` creates and cleans up the Unix socket in a protected directory,
  removes a stale socket at startup, and restricts permissions to the shim only.

## 7. Code organization

```text
rpimonitord/                       workspace root, daemon package
├── Cargo.toml                     [features], optional dependencies per feature
├── src/
│   ├── main.rs                    daemon entry: CLI, wiring, signals, PID file
│   ├── core/
│   │   ├── mod.rs
│   │   ├── config.rs              config parser, contribution registry and strict checker
│   │   ├── plan.rs                compiled KPI plan, KpiId and name lookup
│   │   ├── scheduler.rs           delay, maxinterval, cycle counter
│   │   ├── collection.rs          parallel collection, dependencies, read-only Raw cache
│   │   ├── expressions.rs         regex extraction, expression/DAG parsing, expansion
│   │   ├── bus.rs                 per-module snapshot FIFOs and typed request/reply
│   │   ├── logging.rs             file logging, repeated-message summary, rotation
│   │   ├── host.rs                Host API impl, module registry and tasks
│   │   └── runtime.rs             Tokio runtime, blocking pool, shutdown
│   ├── api/
│   │   ├── mod.rs                 Module trait, ModuleContext, Host API
│   │   ├── snapshot.rs            CycleSnapshot, KpiId, KpiValue (PostProcessed)
│   │   └── messages.rs            DataCollected, alert events, requests/replies
│   └── modules/
│       ├── mod.rs                 cfg-gated registry of module constructors and configuration contributions
│       ├── postprocess/           mandatory Raw state, DAG evaluation, n-1, final snapshot publisher
│       ├── status/                JSON documents
│       ├── alerts/                state machine
│       ├── rrd/                   rrrdb driver (async + blocking pool)
│       ├── web/                   async HTTP server (port 8888)
│       └── snmp/                  MIB/OID + async NDJSON Unix socket server
└── crates/
    ├── snmp-protocol/             NDJSON types shared by snmp ↔ shim
    └── rpimonitord-snmp/          pass_persist shim binary (NDJSON client)
```

The daemon package declares the Cargo features; each one gates its module in
`src/modules/` and its optional dependencies:

```toml
[features]
default = ["status", "alerts", "rrd", "web", "snmp"]
```

The `postprocess` module has no Cargo feature and is always compiled, including
in the light build. `status` and `alerts` pull in no optional dependency; `rrd`
enables the external pinned `rrrdb` crate; `web` enables the HTTP stack; `snmp`
enables the MIB/socket dependencies. The light build is the same package built
with `--no-default-features --features "status alerts rrd web"`; it ships no
`rpimonitord-snmp` shim.

`crates/snmp-protocol` is the only library shared with the shim, so the shim
package `crates/rpimonitord-snmp` depends neither on the daemon nor on its
runtime. Nothing is loaded at runtime.

## 8. Phasing

1. Skeleton and logging: workspace, CLI, `-h`, `-V`, built-in file logging and rotation, and the SUT selector in the e2e harness.
2. Configuration: ordered parser, includes, defaults, `-s`, and side-effect-free `--check-config` with located validation errors. Defaults and strict checks are structured as `ConfigContribution` contributions behind a registry, with the core and `daemon` configuration contributions always compiled and module-specific contributions added with their owning features.
3. Core collection and post-processing semantics: ordered KPI plan and `KpiId` lookup, parallel sources, dependencies, regex extraction into Raw values, timeouts, expression/DAG validation, legacy-compatible plus additive syntax, carry-forward in `postprocess`, and `n-1`.
4. Scheduler and state: LCM scheduling, authoritative Raw state in `postprocess` (with a read-only Core Raw cache for `data.<name>` dependencies), flat typed immutable snapshots ordered by `KpiId`, and bounded module FIFOs.
5. Module framework: `Module` trait and `api` module, Cargo features (all enabled by default), task startup/cancellation, legacy module selection, failure containment, light build without `snmp`, and the mandatory `postprocess` module publishing the final snapshot. Features gate module code, optional dependencies and configuration contributions; a disabled feature contributes no defaults and no checker and leaves configured keys opaque.
6. `status`/JSON and `rrd` modules, including `COUNTER` support in the external `rrrdb` build dependency.
7. `alerts` module and alert state publication.
8. `web` module, including path protection, HTTP routes, and `503` degradation.
9. Daemon orchestration: daemonize, PID file, signals, and optional service-manager integration.
10. Interactive mode `-i`.
11. SNMP: NDJSON Unix socket server and `pass_persist` shim, last.

Each phase is validated against the subset of `tests/rust-e2e` covering the
behaviour it adds, run against the Rust binary through the SUT selector; the
full suite is the release gate once the Rust daemon replaces the Perl one.
