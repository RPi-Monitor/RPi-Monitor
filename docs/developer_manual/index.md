# RPi-Monitor developer manual

This manual documents the Rust implementation of RPi-Monitor: its target
architecture and the parts that are implemented today.

## Modular architecture

The Rust port is designed as a **modular monolith** for embedded Linux. The
Core orchestrates collection and owns the Tokio runtime, while compiled-in
modules implement the application features as asynchronous tasks. A mandatory
`postprocess` module sits between the Core and the bus: it evaluates the
post-process DAG ([directed acyclic graph](https://en.wikipedia.org/wiki/Directed_acyclic_graph)) and publishes the immutable `CycleSnapshot` consumed by the
other modules. The `web` and `snmp` modules are in-process; only the
`pass_persist` shim `rpimonitord-snmp` is a separate process.

<figure>
<img src="images/architecture.drawio.png" alt="Target architecture of the Rust port">
<figcaption>Target architecture of the Rust port</figcaption>
</figure>

The [Modular architecture and Cargo features](modular-architecture.md) chapter
summarises module boundaries, configuration ownership and feature usage.<br>
The [Internal data management](internal-data-management.md) chapter explains
how configuration becomes runtime data and how cycle snapshots reach
modules.<br>
The [Target architecture](target-architecture.md) chapter describes the design
principles, component roles and operating flows in full.<br>
The
[Configuration](configuration.md) chapter documents the configuration code that
is implemented in the repository.
