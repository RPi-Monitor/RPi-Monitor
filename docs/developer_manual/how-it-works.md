# How does it work

This chapter explains how data moves through the daemon during a collection
cycle. The runtime flow described here is the target design: collection,
post-processing, snapshots and FIFOs are planned for phases 3–5. Only
configuration loading and rendering are implemented today. See
[Target architecture](target-architecture.md) for the complete contract and
[Configuration](configuration.md) for the implemented configuration code.

## Configuration is not runtime state

The configuration `Tree` is loaded, resolved and validated once at startup. It
keeps generic ordered maps, arrays, text scalars and source locations, which is
useful to parse legacy files and print the Effective configuration. At startup
each module compiles the part it owns into typed configuration; modules do not
walk the configuration `Tree` during collection.

Runtime data is a **Cycle snapshot**: an immutable, configuration-ordered view
of every KPI for one Collection cycle. Each KPI entry carries its Raw value,
its Post-processed value, the collection timestamp, validity and, when the
Post-processed value is numeric, its numeric interpretation. A snapshot is
built once, cannot be mutated afterwards, and is shared by reference
(`Arc<CycleSnapshot>`) with the consumer modules.

## From collection to publication

1. The scheduler selects the sources due for the next Collection cycle.
2. The Core collects those sources in parallel, with per-source timeouts and
   dependencies on `data.<name>` references. It merges the extracted Raw values
   with retained Raw values from its raw state registry and builds a raw
   snapshot.
3. The Core submits the raw snapshot to the mandatory `postprocess` module
   through a dedicated bounded FIFO, without waiting.
4. `postprocess` carries forward Raw values that were not refreshed, evaluates
   the Post-process DAG in topological order, uses its one retained previous
   Cycle snapshot for `@n-1` references, and builds the final `CycleSnapshot`.
5. `postprocess` publishes `DataCollected(Arc<CycleSnapshot>)` into the bounded
   FIFO of each consumer module, without waiting.
6. Each module consumes its snapshots at its own pace. `rrd` and `alerts`
   process every delivered snapshot in order; `status` and `snmp` replace the
   latest snapshot they keep for on-demand queries. Typed request/reply traffic
   and alert events use separate bus paths.

```text
Core collects due sources
  → merge retained Raw values
  → raw snapshot ── bounded FIFO ──→ postprocess
                                      ├─ carry forward Raw values
                                      ├─ evaluate Post-process DAG (+ n-1)
                                      └─ build final CycleSnapshot
                                           │
                    ┌──────────────────────┼──────────────────────┐
                    ▼                      ▼                      ▼
              FIFO → rrd            FIFO → alerts          FIFO → status / snmp
```

Each consumer subscribes before the first final snapshot, so no module misses
the initial collection cycle.

## Backpressure and drops

Both snapshot paths use the same bounded drop-new rule:

- **Core → `postprocess`:** when the raw FIFO is full, the new raw snapshot is
  rejected, no final snapshot is published for that cycle, and the drop is
  logged. Raw snapshots already queued are still processed.
- **`postprocess` → consumers:** when a consumer FIFO is full, the new final
  snapshot is rejected for that module only. The older snapshots already
  queued remain in place and drain in FIFO order; other modules still receive
  the snapshot. The drop is logged.

The publisher never waits for a full FIFO. A dropped snapshot is not
reconstructed later, and modules never see a snapshot replace one still
waiting in their FIFO. Every drop is logged; repeated identical messages are
summarized as `last log repeated x time`. Queue capacity has a global default
and can be overridden per module.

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
