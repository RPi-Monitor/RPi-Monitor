# RPi-Monitor

This glossary defines the language used to discuss the RPi-Monitor daemon and
the values it collects and presents.

**Core**:
The always-compiled orchestration and collection component: configuration
loading and startup compilation of the KPI plan and `KpiId` lookup, scheduling,
raw collection with a read-only Raw cache used only to resolve `data.<name>`
dependencies, the Tokio runtime, the bus and Host API, module startup, and the
daemon process lifecycle (runtime logging and log rotation, signals and the PID
file).
_Avoid_: daemon, daemon configuration, module

**Daemon**:
The `rpimonitord` process and its lifecycle (daemonize, signals, PID file,
runtime logging and log rotation). It is not a runtime module.
_Avoid_: Core, daemon configuration

**Daemon configuration**:
The always-compiled `daemon` configuration module that owns `daemon.*` defaults,
derived identity fields and validation of daemon parameters such as `loglevel`
and `logfile`; modules validate the `daemon.*` keys they consume. It has no
runtime task.
_Avoid_: Core, daemon process

**KPI**:
A value RPi-Monitor observes or derives about the monitored system.
_Avoid_: metric, datapoint

**Collection cycle**:
One pass in which RPi-Monitor refreshes the KPIs that are due and makes their
current values available to the rest of the application.
_Avoid_: poll, sampling tick

**Cycle snapshot**:
The immutable, flat, typed view of every configured KPI's Post-processed value
for one collection cycle, ordered by `KpiId` and shared as
`Arc<CycleSnapshot>`. It carries each KPI's value, timestamp, validity and
numeric interpretation; Raw values and `n-1` are not part of it.
_Avoid_: partial batch

**KpiId**:
The stable index of a KPI in the compiled KPI plan. All `static` KPIs come
first, then all `dynamic` KPIs, each group in configuration order; it orders
`CycleSnapshot` entries and resolves DAG references.
_Avoid_: metric id, index

**Raw cache**:
The Core's read-only cache of last collected Raw values, used only to resolve
`data.<name>` dependencies during collection. It is not the authoritative Raw
state, which `postprocess` owns.
_Avoid_: raw state, raw state registry

**Raw value**:
The value extracted from a source by its regex before any post-processing,
kept as the string the extraction produced.

**Post-processed value**:
The value of a KPI produced by the post-process DAG from Raw values, or equal
to the Raw value unchanged when no `postprocess` formula is configured.
Downstream modules consume it as the KPI's value.

**Post-process DAG**:
The dependency graph built at startup from the configured `postprocess`
expressions. Nodes are KPIs and edges are inter-KPI references; missing keys
and cycles are configuration errors.

**Effective configuration**:
The configuration values the daemon uses after the documented defaults and
derived fields have been applied. Configured values that are neither absent nor
legacy-falsy are preserved when applying defaults. Once resolved, a value
supplied by a default and an explicitly configured value are indistinguishable.
_Avoid_: resolved config, merged configuration
