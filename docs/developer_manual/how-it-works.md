# Configuration

The configuration block lives in `crates/rpimonitord/src/config/` and is split
into three modules: `loader`, `tree` and `effective`. The module is compiled
into `rpimonitord`, but the CLI does not call it yet: `main.rs` still declares
it with a temporary `#[allow(dead_code)]` attribute.

## How does it work

Configuration handling is a two-stage process centred on a single data
structure, the configuration `Tree`.

<figure>
<img src="images/configuration-flow.drawio.png" alt="Configuration flow from legacy .conf files through the Loader and Effective modules to an EffectiveConfiguration">
<figcaption>Configuration flow from legacy <code>.conf</code> files to the effective configuration</figcaption>
</figure>

### Loading files

`loader::load_files` reads one or more legacy `.conf` files, including files
referenced with `include=`. The files are processed in queue order; malformed
lines, missing or invalid includes, include cycles and shape conflicts stop the
load at the first error.

The loader parses dotted keys and one-based array indices, remaps the legacy
indexed namespaces (`addons`, `static`, `dynamic`, and `status`/`statistics`
content entries), keeps sparse arrays, and records the source file and line of
each value. It builds a `Tree` through the tree shape and slot operations.

The result is a `LoadOutcome` containing the `Tree` and a list of `LoadEvent`
values. On success the list is empty; on failure it holds the first localized
event and the tree built so far.

### The configuration tree

`tree::Tree` is the format-independent ordered configuration representation. It
stores maps that preserve insertion order, sparse arrays, text or numeric
scalars, `undef`, and shared nodes. Each node can carry a `Loc` origin and has a
shape (`Map`, `Array`, `Scalar`, `Undef`). The tree also exposes legacy
truthiness (only `undef`, `""` and `"0"` are falsy) and centralizes shape
policy through `ChildSlot`, `ContainerKind`, `ContainerIntent` and
`ContainerPreparation`. The loader uses `ReplaceLegacyFalsy` to replace absent,
`undef` or legacy-falsy slots and report other shape conflicts; the resolver
uses `PreserveIncompatible` to create missing containers while preserving
existing values.

### Resolving the effective configuration

`effective::resolve` is a pure transformation with no I/O. It takes a `Tree` and
a `ResolveContext` (the version string and the host accounts used for
`daemon.uid`/`daemon.gid`) and returns an `EffectiveConfiguration` with the
resolved `Tree` and a `ResolutionReport`.

Resolution applies documented defaults to `daemon`, `snmpagent` and
`web.page`. Defaults replace only absent or legacy-falsy scalar values; other
configured values are preserved. It also derives values: the root `version`,
`daemon.uid` and `daemon.gid`, the web menu labels, default dynamic intervals
and canonical integer display, the root `maxinterval` from the LCM of dynamic
intervals, and the root `rrd` index of configured entries. Each applied default
or derivation is recorded in the report with its path, previous value or
absence, applied value and available origin.

### Types and relationships

<figure>
<img src="images/configuration-uml.drawio.png" alt="UML class view of the current configuration block">
<figcaption>UML class view of the current configuration block</figcaption>
</figure>

- The `Loader` module creates a `LoadOutcome`. A `LoadOutcome` owns a `Tree` and
  contains `LoadEvent` values, each with a kind, optional source location and
  message.
- The `Effective` module consumes a `Tree` and creates an
  `EffectiveConfiguration`. An `EffectiveConfiguration` owns the resolved
  `Tree` and a `ResolutionReport`.
- `ResolutionReport` stores ordered corrections. Each `ResolutionEntry` records
  whether the correction is a default or a derived value, its field path, the
  previous and applied values, and the origin when known.
- `Loader` and `Effective` are independent modules that share the `Tree` type;
  no production function currently chains them.
