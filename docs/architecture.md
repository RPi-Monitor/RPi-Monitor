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
| P1 | **The Core only orchestrates and collects** | Config, scheduling, collection, expressions, plugin host. No metric state, RRD, alert, web, SNMP, or NDJSON socket logic in the Core. |
| P2 | **One collection pass, one batch per cycle** | Independent sources run in parallel with timeouts, then results are restored to configuration order and published once per cycle as `DataCollected(Arc<CycleBatch>)`. |
| P3 | **The cycle batch is the only shared data** | Each cycle publishes one immutable `DataCollected(Arc<CycleBatch>)`. Plugins derive and own any local state they need (alert state, latest JSON/SNMP view); history is requested directly from `rrd.so` via a bus request (`oneshot`). No state registry lives in the Core. |
| P4 | **Communication over the bus, never direct calls** | A typed request + `oneshot` reply travels on the bus directly between plugins (e.g. `web.so` → `status.so`/`rrd.so`), **without going through the Core**. The Core does not route business requests. |
| P5 | **Native Rust plugins loaded at startup** | `.so` `cdylib` libraries discovered in a protected directory, built from the same workspace, toolchain and lockfile as the daemon, loaded and initialized at startup. Load-time plugin API version/build fingerprint check; never mix builds. No hot reload: any plugin or config change requires a daemon restart. |
| P6 | **One Tokio runtime for Core and plugins** | The Core owns a single Tokio `multi_thread` runtime; scheduling, collection, plugin tasks, HTTP/SNMP servers and the bus are async tasks on it. Plugins receive the runtime `Handle` and typed `PluginContext` from the Host API, create no runtime of their own, and expose async trait methods returning boxed futures. Blocking disk/RRD I/O and heavy serialization run on the blocking pool (`spawn_blocking`), never on runtime workers. Shutdown cancels and joins plugin tasks before unloading `.so` libraries. |
| P7 | **Process boundaries only when justified** | `web.so` and `snmp.so` are in-process and talk to other plugins through the bus/Host API. Only the `pass_persist` shim `rpimonitord-snmp` is external (launched by `snmpd`): it is a client of the NDJSON Unix socket served by `snmp.so`. |
| P8 | **Single configuration source** | Existing `*.conf` files, no migration. Each plugin owns its namespace (`web.*`, etc.); per-metric keys (`rrd`, `min`, `max`) are passed as opaque attributes. |
| P9 | **Controlled loss and restarts** | Bounded queues: a lagging `rrd.so` task writes `U` for missed intervals without backfill. Alerts publish only on state change. All plugins subscribe before the first collection cycle and receive the current data in the first batch. |
| P10 | **Observable compatibility** | The contract is the `tests/rust-e2e` black-box suite and a golden Perl corpus. Unsupported `postprocess` expressions fail loudly at load time. |
| P11 | **Trusted plugins only** | Root-owned directory not writable by others; plugin API version and daemon build fingerprint checked at load. Load failure is logged (plugin skipped unless required). A plugin panic or crash takes down the process: accepted cost. |
| P12 | **Isolated collection critical path** | The collection task only collects → publishes the immutable `CycleBatch`. No disk/RRD I/O, JSON serialization, or plugin wait inside it; blocking work is sent to the blocking pool. Publishing is non-blocking; plugins run as independent async tasks. |

## 3. Overview

![Target architecture](images/architecture.svg)

### Component roles

| Component | Responsibilities |
| --- | --- |
| `Core` | Owns the single Tokio `multi_thread` runtime; parses config, schedules and collects, loads Rust `.so` plugins and spawns their tasks, provides the bus and Host API, handles signals/PID/respawn. Holds no metric state and never handles HTTP/SNMP requests. |
| `Tokio bus` | Broadcasts batched events and carries typed requests/replies between plugins. |
| `rrd.so` | Async task: creates and updates RRD files via `rrrdb` on the blocking pool; serves history read requests through direct bus requests. |
| `alerts.so` | Async task: evaluates rules, holds the state machine, emits `AlertRaised`. |
| `status.so` | Async task: read-only JSON rendering; caches the latest `CycleBatch` from the bus, builds `static`, `dynamic`, `all`, `menu`, ... (heavy rendering/files on the blocking pool), answers JSON bus requests, and writes files in `--noserver`. |
| `web.so` | Async HTTP server in the main process: listens on port 8888, serves static files and JSON/RRD endpoints (file reads on the blocking pool); talks over the async bus/Host API. |
| `snmp.so` | In-process async task: MIB/OID tree logic + async NDJSON Unix socket server; caches the latest `CycleBatch` from the bus and queries `rrd.so` over the bus when needed. |
| `rpimonitord-snmp` | `pass_persist` shim launched by `snmpd`; NDJSON client of the `snmp.so` Unix socket (only process boundary). |

There is no shared state registry in the Core. State is owned where it is
used: `rrd.so` persists history in RRD files, `alerts.so` keeps alert state,
`status.so` and `snmp.so` cache the latest `CycleBatch` received on the bus to
answer on-demand requests, and `web.so` reads static/RRD files from disk (via
the blocking pool) and queries plugins over the bus. Without `status.so`,
collection, RRD and alerts keep working; only JSON export is unavailable.

## 4. Operating flows

### Daemon startup

```text
1. Parse CLI and configuration (+ includes, defaults, UID/GID)
2. Scan the protected plugin directory, check plugin API version and build fingerprint
3. Load plugins, create async tasks on the runtime and subscribe to the bus
4. Run the initial collection cycle and publish the first batch
5. Start web.so (:8888 HTTP) and snmp.so (NDJSON Unix socket) listeners
6. Start the scheduler loop
```

### Collection cycle

```text
tick
  └─ parallel source collection (per-source timeout)
       └─ regex + postprocess
            └─ publish immutable DataCollected(Arc<CycleBatch>)
                 ├─ rrd.so    : writes values / U (blocking pool)
                 ├─ alerts.so : evaluates rules, emits AlertRaised on change
                 ├─ status.so : updates cached batch, regenerates JSON
                 └─ snmp.so   : updates cached batch for OID queries
```

### Web request

```text
browser
  → HTTP :8888 → web.so (async task, inside rpimonitord)
      ├─ static file / RRD → direct datastore read (empty.rrd fallback)
      ├─ /dynamic.json → direct bus request → status.so (latest cached batch)
      └─ /stat/cpu.rrd → RRD file from datastore, bypassing the Core
      ← response → web.so → browser
   The Core is never on an HTTP request path.
```

### SNMP request

```text
snmpd → rpimonitord-snmp (external pass_persist shim)
  → NDJSON Unix socket → snmp.so (async task inside rpimonitord)
  → cached latest batch + direct bus (rrd.so) + MIB/OID logic
  → NDJSON response → PING / GET / NEXT
```

### Shutdown

```text
signal → stop collection → close listeners, cancel and join plugin tasks (timeout)
       → plugin shutdown futures → unload .so libraries
```

## 5. Plugin contract

### Lifecycle

A plugin is loaded only at startup, if configured or explicitly enabled. A `.so`
that is present but not configured is not started. A load or initialization
failure is logged and the plugin is skipped, unless it is marked as required.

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
- Panics are not recovered across plugins; a plugin failure is fatal by design
  (P11).

### Host API

The Core provides only: logs, typed config/attributes, the Tokio runtime
`Handle`, async bus access for event publication and typed requests/replies
between plugins, cancellation tokens, and submission of asynchronous work
(alert commands, etc.). All types come from `plugin-api`. The Core relays no
business requests and owns no metric state; plugins keep their own local views
of the batches they receive.

## 6. Compatibility and known constraints

Must preserve: configuration syntax and key order, CLI and exit codes, help,
`-s` in `Data::Dumper` format, HTTP/JSON endpoints (key order with `serde_json`
and `preserve_order`), RRD schema (5 RRA, `GAUGE`, `COUNTER`, `DERIVE`,
heartbeat 600, `U`), alerts, MIB/OIDs, `pass_persist`, signals and PID file.

Points to address during development:

- `rrrdb` v1 does not yet support `COUNTER`; implement it and test it
  differentially against `rrdtool`.
- Arbitrary Perl `postprocess` expressions will not all be supported: define the
  shipped subset and fail loudly at load time with file and line for the rest.
- Plugins and daemon are distributed together for the same target/libc; there
  is no stable plugin ABI across daemon versions. Decide the third-party plugin
  licensing policy (GPLv3 process).
- Because `web.so` runs in the main process, it inherits daemon privileges: the
  UID/GID drop of the HTTP server from the Perl version is no longer isolated.
  If that isolation remains mandatory, a separate HTTP process connected via a
  socket bridge is required.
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
├── bin/
│   ├── rpimonitord.rs        daemon, CLI, signals, respawn
│   └── rpimonitord-snmp.rs   pass_persist shim (NDJSON client)
└── rrrdb/                    local dependency
```

## 8. Phasing

1. Skeleton: workspace, CLI, ordered configuration parser, `-s`, `-h`, `-V`.
2. Core: parallel collection, expressions, scheduler (LCM), bus.
3. Plugin host: Rust cdylib interface, `plugin-api`, task spawning/cancellation, startup loading, shutdown, load tests.
4. `status`/JSON and `rrd` plugins (with `rrrdb` and `COUNTER`).
5. NDJSON Unix socket server in `snmp.so` + `pass_persist` shim.
6. `alerts` plugin.
7. Orchestrator: daemonize, PID file, signals, respawn, UID/GID.
8. Interactive mode `-i` last.

Each phase is validated against the full e2e suite.
