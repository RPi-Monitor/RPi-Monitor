# Roadmap — Rust port of `rpimonitord`

See the [target architecture](../developer_manual/target-architecture.md) for
the module boundaries, runtime contracts and compatibility decisions behind
these phases.

## Principles

- Proceed in incremental phases, with a verifiable result at each step.
- Preserve observable compatibility with the Perl implementation.
- Detail each phase only when it is implemented.

## Phases

### 1. Rust skeleton and compatibility foundation

Create the workspace and the `rpimonitord` binary, the CLI, `-h` and `-V`,
and the application's file logger with built-in rotation. Add the system under
test (SUT) selector to the e2e tests and the required Perl reference corpus.

**Expected result:** a minimal Rust binary whose basic CLI behaviour can be
compared with Perl's and whose normal logging does not require an external
logger or log rotation service.

### 2. Configuration loading

Implement the ordered configuration parser: read files and includes, defaults,
namespaces and first-appearance indexing. Keep `-s` as the complete effective
configuration dump, including defaults. Add side-effect-free `--check-config`:
it must not start modules or create datastore/webroot files, and must return a
non-zero exit status with file/line diagnostics for invalid configuration.
Normal startup applies documented defaults and fails with file/line
diagnostics on any structural or semantic configuration error, including an
invalid KPI entry, an invalid or unsupported `postprocess` expression, a
missing referenced key, or a dependency cycle; configuration is never repaired
or automatically disabled.
Structure defaults and strict checks as `ConfigContribution` contributions
behind an explicit registry: the core and `daemon` configuration contributions
are always compiled, and module-specific contributions are added with their
owning modules.

**Expected result:** valid legacy configurations load compatibly; `-s` prints
the resolved configuration, `--check-config` validates it without runtime side
effects, and defaults and validation rules come from registered contributions.

### 3. Metrics collection and post-processing

Implement parallel collection with dependencies and timeouts, regex extraction
into Raw values, and the mandatory `postprocess` module: compile the ordered
KPI plan and `KpiId` lookup, build and validate the DAG from configuration,
evaluate the legacy-compatible and additive expression subset (including
`n-1`), apply carry-forward/default semantics, and produce Raw and
PostProcessed values.

**Expected result:** due sources are evaluated in the correct order and produce
Raw and PostProcessed values usable for the cycles; missing keys, cycles and
unsupported expressions fail at load with file and line.

### 4. Scheduler, state and bus

Implement the scheduler (LCM), authoritative Raw state and carry-forward in
`postprocess` (with a read-only Core Raw cache for `data.<name>` dependencies),
flat typed immutable snapshots ordered by `KpiId`, and bounded FIFO delivery
(Core → `postprocess` collected Raw values and `postprocess` → consumer
modules). A full FIFO rejects the newly arriving snapshot while previously
queued snapshots continue to drain. Keep typed request/reply traffic and alert
events on separate paths. Log every snapshot drop and summarize repeated
identical messages.

**Expected result:** each scheduled cycle produces and publishes a complete snapshot, in configuration order.

### 5. Module framework

Define `Module`, `ModuleContext` and the Host API, then set up Cargo features (all enabled by default), startup, selection by legacy options, failure isolation and task shutdown. Cargo features gate module code, optional dependencies and each module's configuration contribution; a disabled feature adds no defaults or derived fields and no checker, and keeps its configured keys opaque in the configuration `Tree`.

**Expected result:** compiled modules can be enabled, disabled and stopped cleanly without stopping the daemon; disabled features leave no defaults or validation rules behind.

### 6. `status` and `rrd` modules

Produce the JSON documents and persist metrics via `rrrdb`, with `COUNTER` support and differential tests.

**Expected result:** JSON and RRD exports are comparable to Perl behaviour.

### 7. `web` module

Implement the async HTTP server, static and RRD files, bus requests to `status`, path protection and `503` degradation.

**Expected result:** HTTP routes and their responses are compatible, without going through the Core.

### 8. `alerts` module

Implement the state machine, events, alert commands and publication of alert state for `status`.

**Expected result:** alerts meet the timing and legacy behaviour.

### 9. Daemon orchestration

Implement daemonize, the PID file, signals and optional service-manager
integration. The daemon must operate normally without systemd; a service
manager may supervise restarts after a process crash.

**Expected result:** the service lifecycle is compatible; an external service manager may supervise restarts but is not required for normal operation.

### 10. Interactive mode `-i`

Implement interactive mode after the daemon has stabilized.

**Expected result:** `-i` mode is compatible and the full e2e suite can serve as the release criterion.

### 11. SNMP and `pass_persist` shim

Implement the NDJSON Unix server, MIB/OID logic, the `-m` option and the
`rpimonitord-snmp` binary as the final development phase. `snmpd` is an optional
integration dependency; the rest of the daemon must work without it.

**Expected result:** `PING`, `GET` and `NEXT` requests are compatible with
`snmpd`.

## Validation

- At each phase: run the subset of `tests/rust-e2e` covering the added behaviour, via the SUT selector.
- Build and test the default feature set and `--no-default-features`/per-feature matrices to verify that disabled features contribute no defaults or checkers and preserve configured keys as opaque data.
- Before replacing Perl: run the full suite and compare the results with the reference corpus captured from Perl.
