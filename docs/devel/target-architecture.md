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
| P1  | **The Core only orchestrates and collects**        | Config, scheduling, collection, expressions, module startup, and the state registry of current metric values (needed to build the cycle snapshot). No history, RRD, alert, web, SNMP, or NDJSON socket logic in the Core.                                                                                                                                                                                                                                                                                        |
| P2  | **One collection pass, one snapshot per cycle**    | Only sources due this tick are collected, in parallel with per-source timeouts; a source referencing `data.<name>` waits for the metrics it reads. Results are restored to configuration order, merged with retained values, and the full current snapshot is published once per cycle as `DataCollected(Arc<CycleSnapshot>)`.                                                                                                                                                                                   |
| P3  | **The cycle snapshot is the only shared data**     | Each cycle publishes one immutable `DataCollected(Arc<CycleSnapshot>)` holding every metric — collected this tick or retained — in configuration order. Modules derive and own any local state they need (alert state, latest JSON/SNMP view); RRD files are read directly from the datastore on the blocking pool. The Core keeps only the current value of each metric, to build the snapshot: no history, no per-module views.                                                                                |
| P4  | **Communication over the bus, never direct calls** | A typed request + `oneshot` reply travels on the bus directly between modules (e.g. `web` → `status`), **without going through the Core**. The Core does not route business requests.                                                                                                                                                                                                                                                                                                                            |
| P5  | **One Tokio runtime for Core and modules**         | The Core owns a single Tokio `multi_thread` runtime; scheduling, collection, module tasks, HTTP/SNMP servers and the bus are async tasks on it. Modules receive the runtime `Handle` and typed `ModuleContext` from the Host API, create no runtime of their own, and expose async trait methods returning boxed futures. Blocking disk/RRD I/O and heavy serialization run on the blocking pool (`spawn_blocking`), never on runtime workers. Shutdown cancels and joins module tasks before the process exits. |
| P6  | **Process boundaries only when justified**         | `web` and `snmp` are in-process and talk to other modules through the bus/Host API. Only the `pass_persist` shim `rpimonitord-snmp` is external (launched by `snmpd`): it is a client of the NDJSON Unix socket served by `snmp`.                                                                                                                                                                                                                                                                                |
| P7  | **Single configuration source**                    | Existing `*.conf` files, no migration. Each module owns its namespace (`web.*`, etc.); per-metric keys (`rrd`, `min`, `max`) are passed as opaque attributes.                                                                                                                                                                                                                                                                                                                                                    |
| P8  | **Bounded per-module snapshot FIFOs**               | Each module has a bounded FIFO for `CycleSnapshot` messages. The Core never waits: if a FIFO is full, it drops the new snapshot for that module and leaves already queued snapshots to drain in order. Dropped snapshots are not reconstructed. Every drop is logged with repeated identical messages summarized as `last log repeated x time`. A global capacity has a default and can be overridden per module. Typed request/reply traffic and alert events use separate bus paths. All modules subscribe before the first collection cycle and receive the first snapshot. |
| P9  | **Observable compatibility**                       | The contract is the `tests/rust-e2e` black-box suite (run against either implementation through a SUT selector) plus a golden corpus captured from the Perl version. Unsupported `postprocess` expressions fail loudly at load time.                                                                                                                                                                                                                                                                             |
| P10 | **Compiled-in modules, failure containment**       | No dynamic loading and no extension ABI. A module whose startup fails is logged and disabled. The release profile sets `panic = "abort"`: a panic or crash aborts the process. A service manager may restart it, but systemd is not required for normal daemon operation.                                                                                                                                                                                                                                                |
| P11 | **Isolated collection critical path**              | The collection task only collects, merges the results into the current snapshot, and publishes it. No disk/RRD I/O, JSON serialization, or module wait inside it; blocking work is sent to the blocking pool. Publishing is non-blocking; modules run as independent async tasks.                                                                                                                                                                                                                                |
| P12 | **Self-contained runtime**                         | Collection, web, storage, logging and log rotation work without external runtime services. Logging and rotation are handled by the application; systemd is optional supervision. SNMP is an optional integration with `snmpd`. Build-time Rust crates are allowed.                                                                                                                                                                                                                                                 |

## 3. Overview

![Target architecture](../images/architecture.drawio.png)

### Component roles

| Component          | Responsibilities                                                                                                                                                                                                                                                                                                                                                                                 |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `Core`             | Owns the single Tokio `multi_thread` runtime; parses config, schedules and collects, keeps the state registry (current value and validity of each metric), instantiates the compiled modules and spawns their tasks, provides the bus and Host API, owns file logging and log rotation, and handles signals and the PID file. Holds no history and never handles HTTP/SNMP requests. |
| `Tokio bus`        | Delivers cycle snapshots through a bounded FIFO per module and carries separate typed requests/replies and alert events between modules.                                                                                                                                                                                                                                                         |
| `rrd`              | Async task: creates and updates RRD files via `rrrdb` on the blocking pool; writes every configured RRD metric on every snapshot (`value` or `U`), as the Perl version does.                                                                                                                                                                                                                     |
| `alerts`           | Async task: evaluates rules on every snapshot against current values, holds the state machine (`alertstate`, `currentalertdate`, `maxalertduration`, `lastsendalertdate`, `resendperiod`, `currentcanceldate`, `cancelvalidation`), emits `AlertRaised`/`AlertCleared`/`AlertResent`, and publishes its full alert state on change so `status` can render the `alert` section of `dynamic.json`. |
| `status`           | Async task: read-only JSON rendering; keeps the latest snapshot from the bus, merges the alert state published by `alerts`, builds `static`, `dynamic`, `all`, `menu`, ... (heavy rendering/files on the blocking pool), answers JSON bus requests, and writes files in `--noserver` unless `--readonly`.                                                                                        |
| `web`              | Async HTTP server in the main process: listens on port 8888, serves static files and JSON/RRD endpoints (file reads on the blocking pool); talks over the async bus/Host API.                                                                                                                                                                                                                    |
| `snmp`             | In-process async task: MIB/OID tree logic + async NDJSON Unix socket server; keeps the latest snapshot from the bus and answers OID queries from it.                                                                                                                                                                                                                                             |
| `rpimonitord-snmp` | `pass_persist` shim launched by `snmpd`; NDJSON client of the `snmp` Unix socket (only process boundary).                                                                                                                                                                                                                                                                                        |

The Core has no history and no module state: its state registry holds only
the current value and validity of each metric, so that it can publish a
complete snapshot every cycle. State is owned where it is used: `rrd`
persists history in RRD files, `alerts` keeps alert state, `status` and
`snmp` keep the latest snapshot received on the bus to answer on-demand
requests, and `web` reads static/RRD files from disk (via the blocking
pool) and queries modules over the bus. Without `status`, collection, RRD and
alerts keep working; only JSON export is unavailable, and `web` answers 503
on JSON endpoints.

### Cycle snapshot

`CycleSnapshot` is an immutable, configuration-ordered snapshot of **every**
metric: name, raw extracted value (a string, as the Perl version produces it),
its numeric interpretation when the value is numeric, the last collection
timestamp, and validity. Static metrics are collected once at startup and
carried in every snapshot; dynamic metrics are refreshed only on their own
interval. Every consumer therefore sees every metric on every tick, which is
what RRD updates, alert evaluation and the JSON/SNMP views rely on.

## 4. Operating flows

### Daemon startup

```text
1. Parse CLI and configuration (+ includes, defaults, daemon.user/group)
2. Validate configuration; apply documented defaults and report invalid entries
3. Instantiate the compiled modules selected by the legacy switches, subscribe them to the bus and spawn their async tasks
4. Collect static metrics once, run the first dynamic cycle and publish the first snapshot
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
       └─ regex + postprocess
            └─ merge into the current snapshot, publish DataCollected(Arc<CycleSnapshot>)
                 ├─ rrd    : writes every configured metric, value or U (blocking pool)
                 ├─ alerts : evaluates rules on current values, emits alert events
                 ├─ status : replaces its snapshot, merges alert state, regenerates JSON
                 └─ snmp   : replaces its snapshot for OID queries
```

Sources that reference `data.<name>` are ordered after the metrics they read
(configuration order is the tie-breaker); only independent sources run in
parallel. This preserves the legacy expansion behaviour without any dependency
declaration in the configuration.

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

- `--check-config` validates the complete configuration and exits without
  starting modules, opening listeners, or creating datastore/webroot files. It
  returns a non-zero status for invalid configuration and prints diagnostics.
- `-s` / `--show` keeps printing the full effective configuration in the
  legacy `Data::Dumper` shape, including values supplied by defaults.
- During normal startup, a setting with a documented default falls back to
  that value and logs the correction. An invalid source entry is disabled with
  a diagnostic while other sources can continue.
- An invalid or unsupported `postprocess` expression is a configuration error:
  report the source file and line and fail startup. Structural file read or
  parse errors also fail startup.

### Lifecycle

Modules are compiled in and instantiated only at startup. A Cargo feature
enables a module; the build ships a fixed set. The legacy switches select which
compiled modules start at runtime, with no new configuration keys:

| Module   | Cargo feature | Started when                                                                                      |
| -------- | ------------- | ------------------------------------------------------------------------------------------------- |
| `status` | `status`      | always                                                                                            |
| `alerts` | `alerts`      | always                                                                                            |
| `rrd`    | `rrd`         | unless `-r`/`--readonly` or `daemon.readonly`                                                     |
| `web`    | `web`         | unless `-n`/`--noserver` or `daemon.noserver`                                                     |
| `snmp`   | `snmp`        | always when compiled (absent in the light build; serves the NDJSON socket for `rpimonitord-snmp`) |

Two daemon binaries are shipped from the same sources: the full daemon with all
modules, and a light daemon built without the `snmp` feature (no NDJSON
socket, no `-m`/`--mib`, and the `rpimonitord-snmp` shim is not built). A
module whose startup fails (port already bound, datastore not writable, socket
creation, ...) is logged and disabled; the remaining modules and the daemon
keep running.

### Rust module interface

- A module is a Rust type in its own directory under `src/modules/`,
  implementing the `Module` trait from the shared `api` module (`src/api/`);
  the trait, `ModuleContext`, bus messages and errors live there. A module's
  code and its optional dependencies are only compiled when its Cargo feature
  is enabled.
- The Core holds the fixed list of module constructors and instantiates, at
  startup, those selected by the legacy switches. Everything is compiled into
  `rpimonitord` with the same toolchain and lockfile: no extension ABI and no
  version or fingerprint check.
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
business requests, owns no history, and keeps only the current metric values
needed to build each snapshot; modules keep their own local views of the
snapshots they receive.

### Bus semantics

- Each module receives snapshots from its own bounded FIFO. The Core uses a
  non-blocking send; when full, it rejects the newly arriving snapshot for that
  module and leaves older queued snapshots in place. The queue drains in FIFO
  order. Drops are logged with repeated identical messages summarized. Queue
  capacity has a global default and per-module overrides.
- Alert events and typed request/reply messages use separate bus paths; a full
  request queue or an expired deadline returns the existing typed error.
- A request carries a deadline (default `daemon.timeout`, the legacy KPI read
  timeout). If the peer is absent, its queue is full or the deadline expires,
  the caller gets a typed error and degrades without blocking: HTTP answers
  `503` on the affected endpoint, `snmp` answers from its last snapshot,
  and the failure is logged.
- Peers subscribe before the first snapshot. On shutdown the host stops
  accepting requests, closes the bus, cancels module tasks, waits for them
  with a timeout, then exits.

## 6. Compatibility and known constraints

Must preserve: configuration file syntax and index order (first-appearance
numbering), CLI options and exit codes, `-h`, `-s` in `Data::Dumper` shape,
HTTP routes and JSON documents (parsed content, not key order), RRD schema
(5 RRA, `GAUGE`, `COUNTER`, `DERIVE`, heartbeat 600, `U`), alerts, MIB/OIDs,
`pass_persist`, signals and PID file. JSON object key order and `Data::Dumper`
line order are not part of the contract: Perl's `JSON` emits hash order, which
is randomized per process, so `serde_json` needs no `preserve_order` feature
and consumers/tests compare parsed structures (or substrings). Array order
(configuration order, paths) is significant.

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
- Arbitrary Perl `postprocess` expressions will not all be supported: define the
  shipped subset and fail loudly at load time with file and line for the rest.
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
│   │   ├── config.rs              config parser and namespaces
│   │   ├── scheduler.rs           delay, maxinterval, cycle counter
│   │   ├── collection.rs          parallel collection, dependencies
│   │   ├── expressions.rs         regex, postprocess, expansion
│   │   ├── bus.rs                 per-module snapshot FIFOs and typed request/reply
│   │   ├── logging.rs             file logging, repeated-message summary, rotation
│   │   ├── host.rs                Host API impl, module registry and tasks
│   │   ├── runtime.rs             Tokio runtime, blocking pool, shutdown
│   │   └── state.rs               state registry, CycleSnapshot builder
│   ├── api/
│   │   ├── mod.rs                 Module trait, ModuleContext, Host API
│   │   ├── snapshot.rs            CycleSnapshot, MetricValue
│   │   └── messages.rs            DataCollected, alert events, requests/replies
│   └── modules/
│       ├── mod.rs                 cfg-gated registry of module constructors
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

`status` and `alerts` pull in no optional dependency; `rrd` enables the
external pinned `rrrdb` crate; `web` enables the HTTP stack; `snmp` enables
the MIB/socket dependencies. The light build is the same package built with
`--no-default-features --features "status alerts rrd web"`; it ships no
`rpimonitord-snmp` shim.

`crates/snmp-protocol` is the only library shared with the shim, so the shim
package `crates/rpimonitord-snmp` depends neither on the daemon nor on its
runtime. Nothing is loaded at runtime.

## 8. Phasing

1. Skeleton and logging: workspace, CLI, `-h`, `-V`, built-in file logging and rotation, and the SUT selector in the e2e harness.
2. Configuration: ordered parser, includes, defaults, `-s`, and side-effect-free `--check-config` with located validation errors.
3. Core collection: parallel sources, dependencies, expressions, and timeouts.
4. Scheduler and state: LCM scheduling, current metric state, complete immutable snapshots, and bounded module FIFOs.
5. Module framework: `Module` trait and `api` module, Cargo features, task startup/cancellation, legacy module selection, failure containment, and light build without `snmp`.
6. `status`/JSON and `rrd` modules, including `COUNTER` support in the external `rrrdb` build dependency.
7. `alerts` module and alert state publication.
8. `web` module, including path protection, HTTP routes, and `503` degradation.
9. Daemon orchestration: daemonize, PID file, signals, and optional service-manager integration.
10. Interactive mode `-i`.
11. SNMP: NDJSON Unix socket server and `pass_persist` shim, last.

Each phase is validated against the subset of `tests/rust-e2e` covering the
behaviour it adds, run against the Rust binary through the SUT selector; the
full suite is the release gate once the Rust daemon replaces the Perl one.
