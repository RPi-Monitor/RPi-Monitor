# RPi-Monitor

This glossary defines the language used to discuss the RPi-Monitor daemon and
the values it collects and presents.

**KPI**:
A value RPi-Monitor observes or derives about the monitored system.
_Avoid_: metric, datapoint

**Collection cycle**:
One pass in which RPi-Monitor refreshes the KPIs that are due and makes their
current values available to the rest of the application.
_Avoid_: poll, sampling tick

**Cycle snapshot**:
The complete current view of the configured KPIs associated with one
collection cycle.
_Avoid_: partial batch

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
The configuration values the daemon uses after legacy defaults and derived
fields have been applied. Configured values that are neither absent nor
legacy-falsy are preserved when applying defaults. Once resolved, a value
supplied by a default and an explicitly configured value are indistinguishable.
_Avoid_: resolved config, merged configuration
