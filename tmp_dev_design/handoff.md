# Handoff — RPi-Monitor Matt Pocock workflow and architecture docs

Written: 2026-12-22 14:09:23 UTC

Every claim in this handoff was true at the time above and may have moved on. Before acting, check the current branch, working tree, relevant docs, and GitHub state.

## User request and authorization

The user approved setting up the Matt Pocock workflow locally and moving/renaming the architecture document. The earlier approved proposal also authorized aligning the architecture, roadmap and diagram with the agreed runtime/configuration decisions. The user now wants another agent to continue from this workspace.

## Current repository state observed

- Root: `/workspace/RPi-Monitor`
- Branch: `rust_architecture_design`, tracking `origin/rust_architecture_design`
- HEAD observed: `7c67dfb docs: set up Matt Pocock workflow`; no commit has been made for the current `/to-spec` work.
- Working tree contains the changes listed below. Re-run `git status` before touching anything.
- A prior `git mv` attempt could not write `.git/index.lock` because `.git` is read-only in this environment. The document was moved with a filesystem rename, so Git currently shows a deletion plus an untracked replacement. Do not retry staging/committing unless repository permissions change.
- No tests were run. `git diff --check` was run and reported no whitespace errors for tracked changes.
- GitHub issue [#455](https://github.com/RPi-Monitor/RPi-Monitor/issues/455) was created for the Rust port spec with `rust-port` and `ready-for-agent` labels. No existing issue was edited, closed or retagged.
- The missing `rust-port` and `ready-for-agent` labels were created for this workflow.

## Changes already present

- Renamed `docs/devel/architecture.md` to `docs/devel/target-architecture.md`.
- Updated `docs/devel/target-architecture.md` for per-module snapshot FIFOs, drop-new behavior, config validation, app-owned logging/rotation, optional systemd supervision, and SNMP last.
- Updated `docs/devel/roadmap.md` to link the target architecture and put SNMP in the final development phase.
- Updated `docs/images/architecture.svg` to describe bounded module FIFOs and built-in log rotation.
- Added `AGENTS.md` with the grill → spec → tickets → implementation workflow, TDD/review guidance and issue safety rules.
- Added `docs/agents/issue-tracker.md` for GitHub Issues, `rust-port`, and standard `ready-for-agent`; added `docs/agents/domain.md` and `docs/agents/triage-labels.md`.
- Added root `GLOSSARY.md` with the canonical terms KPI, collection cycle and cycle snapshot.
- Added ADRs `docs/adr/0001-compiled-in-modular-monolith.md` and `docs/adr/0002-module-fifos-drop-new-snapshots.md`.
- This handoff is saved under `tmp_dev_design/` at the user's request.
- The issue register is `tmp_dev_design/issue-plan.md`. It records spec #455 as created and the provisional ticket list as not yet reviewed or created.
- The local spec body is `tmp_dev_design/spec-rpimonitord-rust-port.md`; it was published as issue #455.

## Settled design decisions

- The updated architecture is authoritative: Rust modular monolith, modules compiled in, shared Tokio runtime, and complete `CycleSnapshot` values. Use “module”, not “plugin”.
- Web stays in the daemon process for v1. The privilege tradeoff is accepted; `daemon.user` / `daemon.group` are ignored with a warning and web file access must be tightly constrained.
- Each module has a bounded FIFO for snapshots. When full, reject the newly arriving snapshot for that module; preserve and drain older queued snapshots in order. Never block Core. Capacity has a global default and per-module overrides. The numeric default remains for `/to-spec`.
- Keep typed request/reply traffic and alert events separate from snapshot FIFOs.
- Log every drop with repeated identical messages summarized in the style `last log repeated x time`.
- `--check-config` is strict and side-effect-free, starts no modules/listeners and creates no files; errors produce non-zero exit status. `-s` remains a full effective config dump including defaults.
- Normal startup applies/logs documented defaults; invalid source entries may be disabled with a diagnostic. Invalid/unsupported `postprocess` expressions and structural config errors stop normal startup.
- A module startup failure such as bind/socket failure is logged and disables that module.
- Normal operation must not require systemd, syslog or external logrotate. Logging/rotation are in-app; systemd is optional supervision. SNMP is an optional `snmpd` integration and its development phase is last.
- Future specs/tickets go to GitHub Issues and receive `rust-port`; ready tickets also receive `ready-for-agent`. Never retag existing issues. Check remote label existence before a future GitHub write; this local setup deliberately did not create labels remotely.

## Suggested continuation

Continue with `/to-tickets` using issue #455 and update `tmp_dev_design/issue-plan.md` before/after each GitHub write. The register's ticket candidates and blocker edges are provisional; present and get approval for the final breakdown before creating tickets. For each newly created issue, record its issue number and date immediately. Review the current diff for consistency and broken references, especially:

1. Make sure the renamed architecture, roadmap and SVG consistently describe the agreed FIFO, startup/config and autonomy behavior.
2. Verify Markdown links and wording in the new `AGENTS.md`, glossary, ADRs and `docs/agents/` files.
3. Do not retag, edit or close existing issues. Do not run tests for these documentation-only changes unless the user asks.
4. Report resulting file changes and any unresolved documentation concern to the user. Do not commit unless the user asks and `.git` is writable.

## Suggested skills

- `perfect-docs` for the final documentation consistency pass.
- `domain-modeling` if changing glossary terms or ADR decisions.
- For future implementation work: `to-spec`, `to-tickets`, `implement`, `tdd`, and `code-review`.
