# Issue plan — Rust port of `rpimonitord`

Updated: 2026-12-22 14:13:21 UTC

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
- Spec S1 has been created; candidate implementation tickets remain unpublished.

## Spec issue

| Key | Planned title | Status | GitHub issue | Labels |
| --- | --- | --- | --- | --- |
| S1 | Rust port of `rpimonitord` using the modular monolith architecture | Created | [#455](https://github.com/RPi-Monitor/RPi-Monitor/issues/455) (2026-12-22) | `rust-port`, `ready-for-agent` |

## Candidate implementation issues

These are proposed vertical slices derived from the accepted spec, architecture
and roadmap. They have not been published. The user must approve granularity
and blockers before any ticket is created. If changed, revise this table first.

| Key | Proposed title | Blocked by | What it delivers | Status | GitHub issue |
| --- | --- | --- | --- | --- | --- |
| T1 | Rust daemon CLI foundation and Perl/Rust e2e selector | None | A Rust binary preserves the basic help/version CLI behavior, and the same black-box cases can select Perl or Rust. | Proposed; awaiting user approval | — |
| T2 | Ordered configuration, effective dump and strict validation | T1 | Operators can load existing ordered config, see defaults with `-s`, and run side-effect-free `--check-config`; built-in file logging and rotation work without external services. | Proposed; awaiting user approval | — |
| T3 | End-to-end KPI collection in JSON | T2 | A configured dynamic KPI can be collected through the Rust daemon and observed in the no-server JSON output. | Proposed; awaiting user approval | — |
| T4 | Scheduled cycle snapshots and bounded module FIFOs | T3 | Multiple KPIs honor intervals/dependencies/timeouts; complete snapshots reach modules in order, and full queues drop/log the incoming snapshot without blocking collection. | Proposed; awaiting user approval | — |
| T5 | RRD history for configured KPIs | T4 | RRD files retain supported data-source types, bounds, archives, `U` behavior and `COUNTER` updates. | Proposed; awaiting user approval | — |
| T6 | Alert evaluation, state and commands | T4 | Alerts trigger, resend and cancel from current KPI state with legacy timing and observable status. | Proposed; awaiting user approval | — |
| T7 | Web HTTP routes and protected file serving | T5, T6 | Users can access compatible JSON, static and RRD endpoints while file access remains allow-listed and canonicalized. | Proposed; awaiting user approval | — |
| T8 | Daemon lifecycle, signals and PID behavior | T3 | The compiled-module daemon starts/stops cleanly, preserves PID/signal behavior, and can operate without systemd supervision. | Proposed; awaiting user approval | — |
| T9 | Interactive configuration mode | T2 | Operators can use the interactive helper to create compatible extraction configuration. | Proposed; awaiting user approval | — |
| T10 | SNMP and `pass_persist` shim (final phase) | T1–T9 | After the other Rust features are complete, the optional SNMP integration supports compatible PING, GET and NEXT behavior. | Proposed; awaiting user approval | — |

## Workflow progress

- [x] Inspect target architecture, roadmap, glossary, ADRs and e2e harness.
- [x] Create this issue register before publishing anything.
- [x] Confirm the public process/e2e test seam with the user.
- [x] Finish the spec draft at `tmp_dev_design/spec-rpimonitord-rust-port.md`.
- [x] Create missing `rust-port` and `ready-for-agent` labels in GitHub.
- [x] Create S1 and record its issue number and creation date above.
- [ ] Get approval for the proposed ticket titles, deliverables and blockers.
- [ ] Create approved tickets in blocker-first order, recording each issue
  number/date here immediately after each creation.
- [ ] Before each GitHub write, verify the `rust-port` and `ready-for-agent`
  labels exist; do not alter any existing issue.
