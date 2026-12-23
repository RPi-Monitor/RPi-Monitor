# Issue plan — Rust port of `rpimonitord`

Updated: 2026-12-23

This file is the handoff-safe register for issues created by `/to-spec` and
`/to-tickets`. Update each row immediately after its GitHub issue is created.
Never recreate a row already marked `created`; verify its issue number in
GitHub first.

## Tracker and labels

- Tracker: GitHub Issues in `RPi-Monitor/RPi-Monitor`.
- Every issue from this workflow: `rust-port`.
- Apply `ready-for-agent` when the spec/ticket has been approved and is ready
  for agent implementation.
- Existing issues are out of scope and must not be relabeled or edited.
- Spec S1 and implementation tickets T1–T14 have been created.

## Spec issue

| Key | Planned title | Status | GitHub issue | Labels |
| --- | --- | --- | --- | --- |
| S1 | Rust port of `rpimonitord` using the modular monolith architecture | Created | [#455](https://github.com/RPi-Monitor/RPi-Monitor/issues/455) (2026-12-22) | `rust-port`, `ready-for-agent` |

## Implementation issues

| Key | Planned title | Blocked by | What it delivers | Status | GitHub issue |
| --- | --- | --- | --- | --- | --- |
| T1 | Rust CLI foundation and e2e SUT selector | None | A Rust binary preserves help/version behavior and the black-box harness can select Perl or Rust. | Created | [#456](https://github.com/RPi-Monitor/RPi-Monitor/issues/456) |
| T2 | Ordered configuration, effective dump and strict validation | T1 | Existing ordered configuration, defaults, `-s`, and side-effect-free `--check-config` work compatibly. | Created | [#457](https://github.com/RPi-Monitor/RPi-Monitor/issues/457) |
| T3 | Application logging and log rotation | T1 | Rust-owned file logging, repeat summaries, and built-in rotation need no external service. | Created | [#458](https://github.com/RPi-Monitor/RPi-Monitor/issues/458) |
| T4 | KPI source collection | T2 | Due sources extract Raw values, respect dependencies/timeouts and disable invalid entries with diagnostics. | Created | [#459](https://github.com/RPi-Monitor/RPi-Monitor/issues/459) |
| T5 | Post-processing and expression DAG | T4 | Supported expressions produce PostProcessed values, resolve dependencies and `n-1`, and fail clearly on invalid configuration. | Created | [#460](https://github.com/RPi-Monitor/RPi-Monitor/issues/460) |
| T6 | Scheduler, cycle snapshots and bounded FIFOs | T5 | Due KPIs publish complete ordered snapshots and full FIFOs drop/log incoming snapshots without blocking collection. | Created | [#461](https://github.com/RPi-Monitor/RPi-Monitor/issues/461) |
| T7 | Compiled module framework | T6 | Modules share the Tokio runtime and bus, support legacy/Cargo selection, isolate failures and shut down cleanly. | Created | [#462](https://github.com/RPi-Monitor/RPi-Monitor/issues/462) |
| T8 | Status module and JSON views | T7 | Status maintains the latest snapshot and serves compatible JSON views through typed bus requests. | Created | [#463](https://github.com/RPi-Monitor/RPi-Monitor/issues/463) |
| T9 | RRD module | T7 | RRD creation and updates preserve data-source types, bounds, archives, unknown values and `COUNTER` behavior. | Created | [#464](https://github.com/RPi-Monitor/RPi-Monitor/issues/464) |
| T10 | Alerts module | T7 | Alerts evaluate KPI state, preserve timing/state and publish state for status. | Created | [#465](https://github.com/RPi-Monitor/RPi-Monitor/issues/465) |
| T11 | Web module and protected file serving | T8, T9 | Compatible HTTP routes serve JSON, static assets and RRD files with canonicalized allow-listed paths. | Created | [#466](https://github.com/RPi-Monitor/RPi-Monitor/issues/466) |
| T12 | Daemon lifecycle, PID and signals | T7 | Daemonization, PID files, signals and orderly shutdown work without systemd. | Created | [#467](https://github.com/RPi-Monitor/RPi-Monitor/issues/467) |
| T13 | Interactive configuration mode | T2 | `-i` retains the interactive extraction helper and compatible stdin flow. | Created | [#468](https://github.com/RPi-Monitor/RPi-Monitor/issues/468) |
| T14 | SNMP module and pass-persist shim | T8, T11, T12 | The optional in-process SNMP module and external shim provide compatible PING, GET and NEXT behavior. | Created | [#469](https://github.com/RPi-Monitor/RPi-Monitor/issues/469) |

## Workflow progress

- [x] Inspect target architecture, roadmap, glossary, ADRs and e2e harness.
- [x] Create this issue register before publishing implementation issues.
- [x] Confirm public process/e2e test seam.
- [x] Finish the spec draft and create S1.
- [x] Verify `rust-port` and `ready-for-agent` labels exist.
- [x] Approve the ticket titles, deliverables and blockers.
- [x] Create tickets T1–T14 in blocker-first order and record them here.
- [ ] Implement the Rust port ticket-by-ticket through the agreed workflow.
