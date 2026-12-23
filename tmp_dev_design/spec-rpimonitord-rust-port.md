## Problem Statement

RPi-Monitor's daemon needs a maintainable Rust implementation that preserves
the observable behavior users rely on while reducing runtime dependencies and
making its responsibilities easier to evolve. The current Perl behavior is the
compatibility reference, including configuration, collection, RRD history,
alerts, HTTP and the optional SNMP integration.

## Solution

Build `rpimonitord` as a self-contained Rust modular monolith. A small Core
parses and validates configuration, schedules KPI collection, maintains the
current state needed to publish a complete cycle snapshot, and hosts compiled-in
modules on one Tokio runtime. Modules own their feature-specific behavior and
communicate through bounded per-module snapshot FIFOs and typed bus messages.
The daemon retains the legacy user-facing contract where specified, reports
unsupported configuration clearly, and does not require systemd or external
log rotation for normal operation. SNMP is delivered in the final development
phase as an optional integration with `snmpd`.

## User Stories

1. As an RPi-Monitor operator, I want to run the Rust daemon with the familiar
   CLI, so that I can replace the Perl daemon without changing routine
   operations.
2. As an operator, I want help, version, effective-configuration and MIB
   commands to retain their documented outputs and exit behavior, so that
   scripts and diagnostics continue to work.
3. As an operator, I want existing configuration files, includes, ordering and
   defaults to keep working, so that my installed configuration needs no
   migration.
4. As an operator, I want a strict configuration-check command that reports
   errors without starting modules or writing files, so that I can validate a
   change safely before restarting the daemon.
5. As an operator, I want the effective configuration dump to show defaults,
   so that I can see the values the daemon will actually use.
6. As a system maintainer, I want invalid settings with documented defaults to
   fall back with a log message, so that recoverable mistakes do not prevent
   unrelated monitoring from running.
7. As a system maintainer, I want invalid source entries to be disabled with a
   diagnostic, so that other configured KPIs can still be collected.
8. As a system maintainer, I want invalid or unsupported `postprocess`
   expressions to stop startup with a file-and-line diagnostic, so that a
   configuration that would compute the wrong KPI is not silently accepted.
9. As an operator, I want due sources to run concurrently while respecting
   dependencies on other KPIs, so that collection is efficient and expansion
   expressions see the expected values.
10. As a consumer module, I want every cycle snapshot to contain the complete
    current KPI state in configuration order, so that I can process a coherent
    view even when a KPI was not refreshed in that cycle.
11. As a consumer module, I want a bounded FIFO of snapshots, so that a slow
    module cannot block collection or consume unbounded memory.
12. As an operator, I want a full FIFO to drop only the newly arriving snapshot
    for that module while older queued snapshots drain in order, so that queue
    overflow has a predictable effect.
13. As an operator, I want every dropped snapshot logged with repeated
    identical messages summarized, so that overload is observable without
    flooding the log.
14. As an operator, I want FIFO capacity to have a shared default and optional
    per-module overrides, so that I can tune a slow module without changing all
    consumers.
15. As an operator, I want logging and log rotation built into the application,
    so that normal daemon operation does not depend on syslog or external
    logrotate.
16. As an operator, I want the daemon to run without systemd, so that it can
    operate in minimal environments; a service manager may supervise restarts
    after a crash.
17. As a user, I want the status module to publish the compatible JSON views,
    so that existing web pages and integrations continue to show current data.
18. As an operator, I want RRD files and updates to retain their data-source
    types, bounds, archives and unknown-value behavior, so that historical
    graphs remain compatible.
19. As an operator, I want alerts to evaluate the current KPI state and retain
    their raise, resend and cancel timing, so that existing alert behavior
    remains predictable.
20. As a web user, I want the familiar HTTP routes and static assets, so that
    the existing interface remains usable.
21. As an operator, I want web file paths restricted to an allow-list and
    canonicalized, so that the in-process web module cannot expose arbitrary
    files with daemon privileges.
22. As an operator, I want a module startup failure to be logged and isolated,
    so that unrelated modules and collection can continue.
23. As an operator, I want the daemon to handle signals and its PID file
    compatibly, so that existing service scripts can manage it.
24. As an operator, I want interactive configuration mode retained, so that I
    can create extraction configuration through the existing helper.
25. As an SNMP user, I want the optional SNMP module and `pass_persist` shim to
    retain compatible PING, GET and NEXT behavior, so that `snmpd` can expose
    monitored KPIs after the rest of the Rust daemon is complete.

## Implementation Decisions

- Use one Rust daemon package with Cargo-feature-gated modules compiled into
  the application; do not load third-party modules dynamically.
- Run Core and modules on one Tokio multi-thread runtime. Keep blocking RRD and
  file work off runtime workers.
- Use complete, immutable, configuration-ordered cycle snapshots as the shared
  KPI view. The Core retains current values only; history and feature state
  remain owned by their modules or by RRD files.
- Give each module a bounded snapshot FIFO. A full FIFO rejects the incoming
  snapshot for that module, preserves queued snapshots, and never blocks Core.
  Keep alert events and typed request/reply traffic separate from these FIFOs.
- Log all snapshot drops, summarizing repeated identical messages. Use one
  default FIFO capacity with per-module overrides; set the numeric default in
  implementation planning.
- Apply documented configuration defaults during normal startup and log when
  an invalid supplied setting falls back. Disable invalid source entries with
  diagnostics. Fail normal startup on structural configuration errors or
  invalid/unsupported `postprocess` expressions.
- Add `--check-config` as a side-effect-free strict validation path. Keep `-s`
  as the complete effective configuration dump including defaults.
- Keep the web module in the daemon process for v1. The daemon keeps its
  starting identity; legacy `daemon.user` / `daemon.group` values are parsed
  and ignored with a warning. Web file access must be canonicalized and
  allow-listed.
- Implement file logging and rotation inside the application. Systemd is
  optional supervision, and SNMP is an optional integration that is developed
  last.
- Preserve documented CLI behavior, config ordering, HTTP/JSON semantic
  content, RRD schema, alert behavior, signals, PID file and interactive mode.
- Use `tests/rust-e2e` as the highest public behavior seam. Add a SUT selector
  so the same black-box cases can run against Perl and Rust, and capture a
  golden corpus from Perl before the switchover.

## Testing Decisions

- Tests verify observable behavior through the real daemon process, not module
  internals. The single primary seam is the existing black-box e2e harness with
  a selector for Perl or Rust.
- Cover CLI and exit codes, effective config and strict validation side
  effects, collection and ordering, snapshot/FIFO drops and logs, JSON and HTTP
  responses, RRD schemas/updates, alert commands and timing, signal/PID
  behavior, interactive mode and the final SNMP integration.
- Compare the Rust implementation with the Perl reference corpus for outputs
  that can be captured from the legacy daemon; compare parsed JSON structures
  rather than randomized object-key order.
- Add focused lower-level tests only for behavior that cannot be observed
  reliably at the process seam.
- Existing prior art: the black-box cases in `tests/rust-e2e`, which currently
  launch the Perl implementation.

## Out of Scope

- A stable third-party module ABI or runtime module loading.
- Mandatory systemd, external log rotation, or a required external logging
  service.
- Privilege separation for the web module in v1.
- Full compatibility with arbitrary Perl `postprocess` expressions. Unsupported
  expressions fail startup with a located diagnostic.
- SNMP implementation before the final development phase.

## Further Notes

- `docs/devel/target-architecture.md` is the consolidated architecture and
  `docs/devel/roadmap.md` is the phase plan.
- The ticket breakdown is not fixed by this spec. `/to-tickets` must propose
  vertical slices and blocking edges, then update `tmp_dev_design/issue-plan.md`
  before creating any ticket.
- Every new spec/ticket created by this workflow gets `rust-port`; ready
  tickets also get `ready-for-agent`. Existing issues remain untouched.
