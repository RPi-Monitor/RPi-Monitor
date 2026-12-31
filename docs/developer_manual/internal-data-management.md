# Internal data management

This chapter describes how the daemon turns the Effective configuration into
runtime data and delivers it to modules. The configuration `Tree` is used at
startup only; runtime data is carried by immutable cycle snapshots.

```text
STARTUP
  .conf files ──▶ Tree ──▶ compiled typed configuration
                    │             ├─ Core: KPI plan, KpiIds and sources
                    │             ├─ postprocess: Post-process DAG
                    │             └─ each module: its own settings
                    └─ validation and `-s` dump only

RUNTIME (one Collection cycle)
  Core collects due sources (read-only Raw cache for data.<name>)
        │ collected Raw values
        ▼
  postprocess (owns authoritative Raw state, carry-forward and n-1)
        │ Arc<CycleSnapshot>
        ▼
  per-module bounded FIFO ──▶ module
```

## Configuration stays a tree

The `Tree` is the internal representation of the configuration: a generic
ordered document loaded from the `.conf` files, resolved with defaults and
derived fields, validated and rendered for the `-s` dump. Its keys, source
locations and scalar representations belong to configuration loading and
rendering; modules do not carry them while collecting data. See
[Configuration](configuration.md) for this pipeline.

## Runtime configuration is compiled

At startup, the Core and each module compile the part of the `Tree` they own
into typed configuration. The Core compiles the KPI declarations into an
ordered KPI plan and assigns each KPI a stable `KpiId`: all `static` KPIs come
first, then all `dynamic` KPIs, each group in configuration order. It exposes a
name-to-`KpiId` lookup for modules that need it. `postprocess` compiles its
expressions into the Post-process DAG with KPI references resolved to
`KpiId`s. Modules never walk the `Tree` during collection.

## The CycleSnapshot

A `CycleSnapshot` is a flat, typed, configuration-ordered view of every KPI for
one Collection cycle, indexed by `KpiId`. Each entry carries the Post-processed
value, its collection timestamp, its validity and, when numeric, its numeric
interpretation. A published snapshot is immutable and shared as
`Arc<CycleSnapshot>`: readers do not lock collection and do not copy KPI data.
The snapshot contains only KPI runtime data; it holds no configuration keys,
source locations, Raw values or `n-1`.

## Raw state and the Core cache

`postprocess` owns the authoritative Raw state: the Raw values it retains for
carry-forward, the Post-process DAG, and the previous-cycle snapshot used for
`@n-1` references. It receives the Raw values collected for the cycle and
updates its state before evaluating the DAG.

The Core keeps a read-only Raw cache used only to resolve `data.<name>`
dependencies while collecting sources. This cache is not the authoritative Raw
state and is never used to produce published values; `postprocess` remains the
sole owner of carry-forward and post-processing.

## Producing and delivering a cycle

1. The Core collects the sources due for the cycle, using its read-only Raw
   cache to resolve `data.<name>` dependencies, and submits the collected Raw
   values to `postprocess` through a dedicated bounded FIFO.
2. `postprocess` updates its authoritative Raw state (carry-forward), evaluates
   the Post-process DAG and builds the complete snapshot.
3. It publishes that snapshot once for the whole cycle. Modules never receive
   per-cell updates or a partially updated cycle.
4. Each module receives `Arc<CycleSnapshot>` through its own bounded FIFO. A
   full FIFO rejects the new snapshot for that module only, preserving queued
   snapshots in order, as decided in
   `docs/adr/0002-module-fifos-drop-new-snapshots.md`.

Each consumer subscribes before the first final snapshot, so no module misses
the initial collection cycle. Typed request/reply traffic and alert events use
separate bus paths. Data representation and transport are separate choices: a
module that only needs the latest state can use a latest-state transport
without changing the snapshot; the current choice is a bounded FIFO per module.

## Backpressure and drops

Both snapshot paths use the same bounded drop-new rule:

- **Core → `postprocess`:** when the raw-value FIFO is full, the new raw input
  is rejected, no final snapshot is published for that cycle, and the drop is
  logged. Raw inputs already queued are still processed.
- **`postprocess` → consumers:** when a consumer FIFO is full, the new final
  snapshot is rejected for that module only. The older snapshots already queued
  remain in place and drain in FIFO order; other modules still receive the
  snapshot. The drop is logged.

The publisher never waits for a full FIFO. A dropped snapshot is not
reconstructed later, and modules never see a snapshot replace one still waiting
in their FIFO. Every drop is logged; repeated identical messages are summarized
as `last log repeated x time`. Queue capacity has a global default and can be
overridden per module.

## Why not a shared tree?

An alternative would be a mutable tree shared between the Core and the
modules, holding cycle `n` and `n-1`, with modules notified of changes and
reading what they need. That model would require locking or atomic
coordination while the Core writes: a module could observe a partially updated
cycle, or hold the lock while awaiting I/O and delay collection. It would also
expose `n-1` to every module even though only `postprocess` needs it.

Immutable cycle snapshots avoid those constraints. The Core and `postprocess`
build a complete value and publish it atomically; modules read a coherent
snapshot without locking the collection path. Per-module FIFOs preserve the
order of cycles and isolate a slow module from the others. The snapshot also
contains only KPI runtime data, not configuration keys or source locations.

## Data ownership

| Data                                                     | Owner and form                                     |
| -------------------------------------------------------- | -------------------------------------------------- |
| Configuration                                            | `Tree`, startup only                               |
| Compiled settings, KPI plan, `KpiId`                     | Core and each module, startup                      |
| Read-only Raw cache for `data.<name>` dependencies       | Core, during collection                            |
| Authoritative Raw state, carry-forward and `n-1`         | `postprocess`                                      |
| Published cycle                                          | immutable `Arc<CycleSnapshot>`, ordered by `KpiId` |
| Per-cycle delivery                                       | bounded FIFO per module                            |
