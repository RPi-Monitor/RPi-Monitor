# Target architecture — Rust port of RPi-Monitor

## 1. Objective

RPi-Monitor is rewritten in Rust as a **modular monolith** for embedded Linux,
while preserving the observable behaviour of the current implementation. The
Core orchestrates and collects; features are native Rust `.so` plugins loaded
dynamically when the daemon starts and run as async tasks on the shared Tokio
runtime. Plugins and daemon are always compiled and shipped together.

## 2. Architecture principles

These rules directly guide development:

| # | Principle | Concrete application |
| --- | --- | --- |
| P1 | **The Core only orchestrates and collects** | Config, scheduling, collection, expressions, plugin host, and the state registry of current metric values (needed to build the cycle snapshot). No history, RRD, alert, web, SNMP, or NDJSON socket logic in the Core. |
| P2 | **One collection pass, one snapshot per cycle** | Only sources due this tick are collected, in parallel with per-source timeouts; a source referencing `data.<name>` waits for the metrics it reads. Results are restored to configuration order, merged with retained values, and the full current snapshot is published once per cycle as `DataCollected(Arc<CycleSnapshot>)`. |
| P3 | **The cycle snapshot is the only shared data** | Each cycle publishes one immutable `DataCollected(Arc<CycleSnapshot>)` holding every metric — collected this tick or retained — in configuration order. Plugins derive and own any local state they need (alert state, latest JSON/SNMP view); RRD files are read directly from the datastore on the blocking pool. The Core keeps only the current value of each metric, to build the snapshot: no history, no per-plugin views. |
| P4 | **Communication over the bus, never direct calls** | A typed request + `oneshot` reply travels on the bus directly between plugins (e.g. `web.so` → `status.so`), **without going through the Core**. The Core does not route business requests. |
| P5 | **Native Rust plugins loaded at startup** | `.so` `cdylib` libraries discovered in a protected directory, built from the same workspace, toolchain and lockfile as the daemon, loaded and initialized at startup. Load-time plugin API version/build fingerprint check; never mix builds. No hot reload: any plugin or config change requires a daemon restart. |
| P6 | **One Tokio runtime for Core and plugins** | The Core owns a single Tokio `multi_thread` runtime; scheduling, collection, plugin tasks, HTTP/SNMP servers and the bus are async tasks on it. Plugins receive the runtime `Handle` and typed `PluginContext` from the Host API, create no runtime of their own, and expose async trait methods returning boxed futures. Blocking disk/RRD I/O and heavy serialization run on the blocking pool (`spawn_blocking`), never on runtime workers. Shutdown cancels and joins plugin tasks before unloading `.so` libraries. |
| P7 | **Process boundaries only when justified** | `web.so` and `snmp.so` are in-process and talk to other plugins through the bus/Host API. Only the `pass_persist` shim `rpimonitord-snmp` is external (launched by `snmpd`): it is a client of the NDJSON Unix socket served by `snmp.so`. |
| P8 | **Single configuration source** | Existing `*.conf` files, no migration. Each plugin owns its namespace (`web.*`, etc.); per-metric keys (`rrd`, `min`, `max`) are passed as opaque attributes. |
| P9 | **Controlled loss and restarts** | Bounded queues: a lagging plugin misses snapshots and resumes at the next one; missed intervals are not reconstructed. Alerts publish on state change, send the raise command after `maxalertduration` then every `resendperiod`, and send the cancel command after `cancelvalidation`. All plugins subscribe before the first collection cycle and receive the first snapshot. |
| P10 | **Observable compatibility** | The contract is the `tests/rust-e2e` black-box suite (run against either implementation through a SUT selector) plus a golden corpus captured from the Perl version. Unsupported `postprocess` expressions fail loudly at load time. |
| P11 | **Trusted plugins only** | Root-owned directory not writable by others; plugin API version and daemon build fingerprint checked at load. Load failure is logged and the affected feature is disabled. The release profile sets `panic = "abort"`: a plugin panic or crash aborts the process, and the service manager (systemd `Restart=on-failure`) restarts it. Accepted cost. |
| P12 | **Isolated collection critical path** | The collection task only collects, merges the results into the current snapshot, and publishes it. No disk/RRD I/O, JSON serialization, or plugin wait inside it; blocking work is sent to the blocking pool. Publishing is non-blocking; plugins run as independent async tasks. |

## 3. Overview

![Target architecture](images/architecture.svg)

### Component roles

| Component | Responsibilities |
| --- | --- |
| `Core` | Owns the single Tokio `multi_thread` runtime; parses config, schedules and collects, keeps the state registry (current value and validity of each metric), loads Rust `.so` plugins and spawns their tasks, provides the bus and Host API, handles signals and the PID file. Holds no history and never handles HTTP/SNMP requests. |
| `Tokio bus` | Broadcasts the cycle snapshot and alert events, and carries typed requests/replies between plugins. |
| `rrd.so` | Async task: creates and updates RRD files via `rrrdb` on the blocking pool; writes every configured RRD metric on every snapshot (`value` or `U`), as the Perl version does. |
| `alerts.so` | Async task: evaluates rules on every snapshot against current values, holds the state machine (`alertstate`, `currentalertdate`, `maxalertduration`, `lastsendalertdate`, `resendperiod`, `currentcanceldate`, `cancelvalidation`), emits `AlertRaised`/`AlertCleared`/`AlertResent`, and publishes its full alert state on change so `status.so` can render the `alert` section of `dynamic.json`. |
| `status.so` | Async task: read-only JSON rendering; keeps the latest snapshot from the bus, merges the alert state published by `alerts.so`, builds `static`, `dynamic`, `all`, `menu`, ... (heavy rendering/files on the blocking pool), answers JSON bus requests, and writes files in `--noserver` unless `--readonly`. |
| `web.so` | Async HTTP server in the main process: listens on port 8888, serves static files and JSON/RRD endpoints (file reads on the blocking pool); talks over the async bus/Host API. |
| `snmp.so` | In-process async task: MIB/OID tree logic + async NDJSON Unix socket server; keeps the latest snapshot from the bus and answers OID queries from it. |
| `rpimonitord-snmp` | `pass_persist` shim launched by `snmpd`; NDJSON client of the `snmp.so` Unix socket (only process boundary). |

The Core has no history and no plugin state: its state registry holds only
the current value and validity of each metric, so that it can publish a
complete snapshot every cycle. State is owned where it is used: `rrd.so`
persists history in RRD files, `alerts.so` keeps alert state, `status.so` and
`snmp.so` keep the latest snapshot received on the bus to answer on-demand
requests, and `web.so` reads static/RRD files from disk (via the blocking
pool) and queries plugins over the bus. Without `status.so`, collection, RRD and
alerts keep working; only JSON export is unavailable, and `web.so` answers 503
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
2. Scan the protected plugin directory, check plugin API version and build fingerprint
3. Load plugins, create async tasks on the runtime and subscribe to the bus
4. Collect static metrics once, run the first dynamic cycle and publish the first snapshot
5. Start web.so (:8888 HTTP) and snmp.so (NDJSON Unix socket) listeners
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
                 ├─ rrd.so    : writes every configured metric, value or U (blocking pool)
                 ├─ alerts.so : evaluates rules on current values, emits alert events
                 ├─ status.so : replaces its snapshot, merges alert state, regenerates JSON
                 └─ snmp.so   : replaces its snapshot for OID queries
```

Sources that reference `data.<name>` are ordered after the metrics they read
(configuration order is the tie-breaker); only independent sources run in
parallel. This preserves the legacy expansion behaviour without any dependency
declaration in the configuration.

### Web request

```text
browser
  → HTTP :8888 → web.so (async task, inside rpimonitord)
      ├─ static file / RRD → direct datastore read (empty.rrd fallback)
      ├─ /dynamic.json → direct bus request → status.so (latest snapshot + alert state)
      └─ /stat/cpu.rrd → RRD file from datastore, bypassing the Core
      ← response → web.so → browser
   The Core is never on an HTTP request path.
```

### SNMP request

```text
snmpd → rpimonitord-snmp (external pass_persist shim)
  → NDJSON Unix socket → snmp.so (async task inside rpimonitord)
  → latest snapshot + MIB/OID logic
  → NDJSON response → PING / GET / NEXT
```

### Shutdown

```text
signal → stop collection → close listeners, cancel and join plugin tasks (timeout)
       → plugin shutdown futures → unload .so libraries
```

## 5. Plugin contract

### Lifecycle

Plugins are loaded only at startup. The build ships a fixed set; the legacy
switches select which ones start, with no new plugin keys:

| Plugin | Started when |
| --- | --- |
| `status.so` | always |
| `alerts.so` | always |
| `rrd.so` | unless `-r`/`--readonly` or `daemon.readonly` |
| `web.so` | unless `-n`/`--noserver` or `daemon.noserver` |
| `snmp.so` | always (serves the NDJSON socket for `rpimonitord-snmp`) |

Any other `.so` found in the plugin directory is ignored and logged. A load or
initialization failure is logged and the affected feature is disabled; the
remaining plugins and the daemon keep running.

### Rust plugin interface

- A plugin is a Rust `cdylib` exporting a single entry point returning
  `Box<dyn Plugin>`; the trait, context, bus messages and errors live in the
  shared `plugin-api` crate.
- Host and plugins are compiled together with the same Rust toolchain,
  dependency lockfile, profile and target. The Rust ABI is deliberately not
  stable; mismatched builds are never deployed and are rejected at load time by
  the plugin API version + build fingerprint.
- Async trait methods return boxed futures (`BoxFuture`); the Core receives the
  runtime `Handle`, bus endpoints and cancellation token through
  `PluginContext`, and spawns/tracks the tasks. Plugins create no runtime and
  no OS thread of their own.
- Blocking calls are forbidden on runtime workers: RRD/file I/O and heavy
  serialization must use `spawn_blocking` (or async I/O). Bounded queues and
  overflow follow P9.
- Shutdown cancels the plugin tasks, awaits completion (timeout), then drops the
  plugin and unloads the library; no code from the `.so` may still be running.
- Panics are not recovered across plugins; the release profile uses
  `panic = "abort"`, so a panic in any plugin task aborts the process and the
  service manager restarts it (P11).

### Host API

The Core provides only: logs, typed config/attributes, the Tokio runtime
`Handle`, async bus access for event publication and typed requests/replies
between plugins, cancellation tokens, and submission of asynchronous work
(alert commands, etc.). All types come from `plugin-api`. The Core relays no
business requests, owns no history, and keeps only the current metric values
needed to build each snapshot; plugins keep their own local views of the
snapshots they receive.

### Bus semantics

- Snapshots and alert events are broadcasts on bounded channels; a subscriber
  that lags skips to the next snapshot (P9).
- A request carries a deadline (default `daemon.timeout`, the legacy KPI read
  timeout). If the peer is absent, its queue is full or the deadline expires,
  the caller gets a typed error and degrades without blocking: HTTP answers
  `503` on the affected endpoint, `snmp.so` answers from its last snapshot,
  and the failure is logged.
- Peers subscribe before the first snapshot. On shutdown the host stops
  accepting requests, closes the bus, cancels plugin tasks, waits for them
  with a timeout, then unloads the `.so` files.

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
  configuration, prints the MIB to stdout and exits 0 without starting plugins
  or the runtime; `-s`/`--show` prints the configuration and exits 0.
  `-r`/`--readonly` (or `daemon.readonly`) skips `rrd.so` and the JSON files
  written to `webroot`, leaving `/static.json`, `/dynamic.json` and SNMP
  available; `-n`/`--noserver` skips `web.so`. `daemon.sharedmemkey` is
  parsed and ignored with a startup warning: the in-process bus replaces
  `IPC::ShareLite` shared memory.
- Arbitrary Perl `postprocess` expressions will not all be supported: define the
  shipped subset and fail loudly at load time with file and line for the rest.
- Plugins and daemon are distributed together for the same target/libc; there
  is no stable plugin ABI across daemon versions. Decide the third-party plugin
  licensing policy (GPLv3 process).
- **Privileges (decided for v1).** The daemon keeps the privileges it is started
  with and does not drop to `daemon.user`/`daemon.group`; those keys are parsed
  and ignored with a startup warning. Because `web.so` runs in the main process,
  the HTTP server no longer gets the UID/GID drop the Perl version applied in
  its forked server process, so a path-traversal defect in `web.so` would
  expose files with the daemon's privileges. This is accepted to keep one
  process and one runtime: `web.so` must canonicalize every path and serve only
  from an allow-list. If privilege separation becomes mandatory, the HTTP
  server moves to a separate process connected through the bus bridge.
- **Failure domain.** Core and plugins share one process: a panic (abort) or a
  crash stops collection, RRD and HTTP together. The Perl version's internal
  parent/child respawn and its "respawning too fast" guard are replaced by the
  service manager (`Restart=on-failure`, `RestartSec`), which also owns the
  restart loop around `daemonize`. The PID file keeps its legacy format.
- `snmp.so` creates and cleans up the Unix socket in a protected directory,
  removes a stale socket at startup, and restricts permissions to the shim only.

## 7. Code organization

```text
rpimonitord/
├── Cargo.toml
├── crates/
│   ├── plugin-api/           Rust Plugin trait, context, shared types, Host API
│   ├── core/                 config, collection, expressions, bus, host, runtime
│   ├── snmp-protocol/        NDJSON types shared by snmp.so ↔ shim
│   └── plugins/
│       ├── rrd/              rrrdb driver (async + blocking pool)
│       ├── alerts/           state machine
│       ├── status/           JSON documents
│       ├── web/              async HTTP server (port 8888)
│       └── snmp/             MIB/OID + async NDJSON Unix socket server
└── bin/
    ├── rpimonitord.rs        daemon, CLI, signals, PID file
    └── rpimonitord-snmp.rs   pass_persist shim (NDJSON client)
```

`rrrdb` is an external crate living in its own repository, pinned as a
dependency of `rrd.so`.

## 8. Phasing

1. Skeleton: workspace, CLI, ordered configuration parser, `-s`, `-h`, `-V`; SUT selector in the e2e harness.
2. Core: parallel collection, expressions, scheduler (LCM), bus.
3. Plugin host: Rust cdylib interface, `plugin-api`, task spawning/cancellation, startup loading, shutdown, load tests.
4. `status`/`JSON` and `rrd` plugins (with the external `rrrdb` crate and `COUNTER`).
5. NDJSON Unix socket server in `snmp.so` + `pass_persist` shim.
6. `alerts` plugin.
7. Orchestrator: daemonize, PID file, signals, systemd restart contract.
8. Interactive mode `-i` last.

Each phase is validated against the subset of `tests/rust-e2e` covering the
behaviour it adds, run against the Rust binary through the SUT selector; the
full suite is the release gate once the Rust daemon replaces the Perl one.
