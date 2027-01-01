# Configuration

The generic configuration block lives in `crates/rpimonitord/src/config/` and
is split into four modules: `loader`, `tree`, `dumper` and `contribution`.
Configuration owners live in `crates/rpimonitord/src/modules/` and provide
`ConfigContribution` implementations. The composition root in
`modules/mod.rs` builds the static `ConfigRegistry` in the fixed order `core`,
`daemon` configuration, `postprocess`, `status`, `snmp` and `rrd`. At this
stage every contribution is compiled unconditionally; Cargo-feature gating is
still target work.

This chapter documents the current implementation. The target architecture
keeps feature-owned strict checks and Cargo-feature-gated contributions; see
[Feature-owned configuration contributions](target-architecture.md#feature-owned-configuration-contributions).

## How does it work

Loading, registry-driven resolution and rendering form a three-stage process
centred on a single data structure, the configuration `Tree`.

<figure>
<img src="images/configuration-flow.drawio.png" alt="Configuration flow from .conf files through the Loader, the ordered ConfigRegistry contributions and the Tree to the Dumper and rendered JSON">
<figcaption>Configuration flow from <code>.conf</code> files through loading and registry-driven resolution to the rendered JSON</figcaption>
</figure>

`loader::load_files` reads the `.conf` files, including files referenced
with `include=`, remaps the indexed namespaces and builds an ordered
`Tree` that records the source file and line of each value. Malformed lines,
missing or invalid includes, include cycles and shape conflicts stop the load
at the first error; `LoadOutcome` carries the `Tree` and the first localized
`LoadEvent`.

The `tree` module provides the format-independent ordered `Tree` shared by all
three stages: ordered maps, sparse arrays, text or numeric scalars, `undef`,
shared nodes and per-node source locations. It carries no file-format or
resolution policy.

The `contribution` module defines the generic `ConfigContribution` contract,
`ResolveContext`, `Diagnostic` types and the ordered `ConfigRegistry`. The
registry takes the `Tree` and a `ResolveContext` (the version string and host
accounts), applies every contribution in order, mutates the tree in place and
returns it. It contains no feature-specific rules. Resolution applies defaults
and derived fields owned by each contribution: the `core` contribution sets
the root `version`, dynamic interval default and `maxinterval`; the `daemon`
configuration contribution owns `daemon.*` defaults and derived `uid`/`gid`;
`status` owns `web.page` defaults, derived `web.menu` and web content
containers; `snmp` owns `snmpagent.*` defaults; `rrd` derives the shared root
`rrd` index; and the always-compiled `postprocess` contribution registers
without adding defaults yet. Contributions replace only absent or
legacy-falsy values (`undef`, `""` and `"0"`), and resolution stays pure with
no I/O, printing or logging. The resolved configuration is the `Tree` itself:
there is no wrapper type and no resolution report. The registry also exposes
ordered validation that stops at the first structured `Diagnostic`; wiring
that validation into strict checking remains future work.

`dumper::render(&Tree)` serializes any `Tree` as pretty-printed JSON. It
preserves map and array order, renders scalars as JSON strings, renders `undef`
and sparse array holes as `null`, and expands shared nodes at each occurrence.
The renderer is pure, performs no I/O and does not apply defaults or interpret
values. The `show` module chains loading, command-line overrides, resolution
and rendering for `-s`/`--show`.

### Types and relationships

<figure>
<img src="images/configuration-uml.drawio.png" alt="UML class view of the current configuration block">
<figcaption>UML class view of the current configuration block</figcaption>
</figure>

- The `Loader` module creates a `LoadOutcome` and owns legacy value semantics
  and file parsing; it no longer applies RPi-Monitor defaults or derivations.
- The `ConfigRegistry` in `config/contribution.rs` owns ordered resolution over
  the `Tree`; owner contributions in `modules/` supply defaults and derived
  fields.
- A `LoadOutcome` owns a `Tree` and contains `LoadEvent` values, each with a
  kind, optional source location and message.
- The `dumper` module owns the JSON dump format. `render(&Tree) -> Result<String, DumperError>`
  is a pure function that returns the serialized tree and performs no output.
- `Tree` is the only configuration type, shared by loading, resolution and
  rendering.
- `main.rs` keeps the entry point; `cli.rs` parses options and applies
  command-line daemon overrides, while `show.rs` chains loading, resolution and
  rendering for `-s`/`--show`: it runs `loader::load_files`, applies the CLI
  overrides through `cli`, resolves through `modules::config_registry()` and
  passes the resulting tree to `dumper::render`.

### Example: monitoring RAM usage

Consider a configuration that exposes total RAM as a static metric and used RAM
as a dynamic metric:

```ini
static.1.name=memory_total
static.1.source=awk '/^MemTotal:/ {print $2}' /proc/meminfo
static.1.regexp=(.*)
static.1.postprocess=$1/1024

dynamic.1.name=memory_used
dynamic.1.source=awk '/^MemTotal:/ {t=$2} /^MemAvailable:/ {a=$2} END {print t-a}' /proc/meminfo
dynamic.1.regexp=(.*)
dynamic.1.postprocess=$1/1024
dynamic.1.rrd=GAUGE

web.status.1.title=Memory
web.status.1.content.1.title=RAM
web.status.1.content.1.line.1="Used: " + Percent(data.memory_used,data.memory_total) + " (" + data.memory_used + " MB / " + data.memory_total + " MB)"
```

#### Step 1: loading (`loader::load_files`)

The loader parses the files, remaps the indices (`static.1` → `[0]`,
`dynamic.1` → `[0]`, `content.1` → `[0]`), and returns the raw `Tree`:

```text
root (Map)
├─ static (Array)
│  └─ [0] (Map)                                      @ data.conf:1
│     ├─ name        = Scalar "memory_total"  (Text)
│     ├─ source      = Scalar "awk '/^MemTotal:/ {print $2}' /proc/meminfo"
│     ├─ regexp      = Scalar "(.*)"         (Text)
│     └─ postprocess = Scalar "$1/1024"      (Text)
├─ dynamic (Array)
│  └─ [0] (Map)                                      @ data.conf:6
│     ├─ name        = Scalar "memory_used"  (Text)
│     ├─ source      = Scalar "awk '/^MemTotal:/ {t=$2} /^MemAvailable:/ {a=$2} END {print t-a}' /proc/meminfo"
│     ├─ regexp      = Scalar "(.*)"         (Text)
│     ├─ postprocess = Scalar "$1/1024"      (Text)
│     └─ rrd         = Scalar "GAUGE"        (Text)
├─ web (Map)
│  └─ status (Array)
│     └─ [0] (Map)
│        ├─ title = Scalar "Memory"          (Text)
│        └─ content (Array)
│           └─ [0] (Map)
│              ├─ title = Scalar "RAM"       (Text)
│              └─ line (Array)
│                 └─ [0] = Scalar "\"Used: \" + Percent(data.memory_used,data.memory_total) + ..."
└─ counter (Array)
   ├─ [0] (Map) { static: "1", dynamic: "1" }  (Number)
   └─ [1] (Map) { status: "1" }               (Number)
```

At this stage the tree contains only what the `.conf` files declared: there is
no `daemon`, no `version`, no `maxinterval`, no `rrd` index, no `web.menu` and
no `dynamic.1.interval`.

#### Step 2: resolving (`modules::config_registry().resolve`)

The same `Tree` is mutated in place and returned. Defaults and derived fields
are now present:

```text
resolved Tree
root (Map)
├─ version (Text) = "..."                                   ← derived
├─ static (Array)
│  └─ [0] (Map) ... unchanged
├─ dynamic (Array)
│  └─ [0] (Map)
│     ├─ name / source / regexp / postprocess / rrd ... unchanged
│     └─ interval = Scalar "1" (Number)                    ← default
├─ daemon (Map)                                             ← created + defaults
│  ├─ user            = "pi"                      (Text)
│  ├─ group           = "pi"                      (Text)
│  ├─ addr            = "0.0.0.0"                 (Text)
│  ├─ port            = "8888"                    (Number)
│  ├─ noserver        = "0"                       (Number)
│  ├─ readonly        = "0"                       (Number)
│  ├─ delay           = "10"                      (Number)
│  ├─ defaultinterval = "1"                       (Number)
│  ├─ timeout         = "5"                       (Number)
│  ├─ loglevel        = "0"                       (Number)
│  ├─ sharedmemkey    = "20130906"                (Number)
│  ├─ webroot         = "/usr/share/rpimonitor/web" (Text)
│  ├─ datastore       = "/var/lib/rpimonitor"     (Text)
│  ├─ logfile         = "/dev/null"               (Text)
│  ├─ uid             = "1000"                    (Number)  ← derived
│  └─ gid             = "1000"                    (Number)  ← derived
├─ snmpagent (Map)                                          ← created + defaults
│  ├─ rootoid         = ".1.3.6.1.4.1"            (Text)
│  ├─ enterpriseoid   = "54321"                   (Number)
│  ├─ rpimonitoroid   = "42"                      (Number)
│  ├─ mibname         = "RPIMONITOR-MIB"          (Text)
│  ├─ lastupdate      = "201802030000Z"           (Text)
│  ├─ moduleidentity  = "rpi-experiences"         (Text)
│  ├─ organisation    = "RPi-Monitor"             (Text)
│  ├─ contactionfo    = "http://rpi-experiences.blogspot.fr/" (Text)
│  ├─ description     = "description"             (Text)
│  └─ revision        = "201802030000Z"           (Text)
├─ web (Map)
│  ├─ page (Map)                                            ← created + defaults
│  │  ├─ icon         = "img/logo.png"            (Text)
│  │  ├─ menutitle    = "'RPi-Monitor  <sub>('+data.hostname+')</sub>'" (Text)
│  │  └─ pagetitle    = "'RPi-Monitor ('+data.hostname+')'"            (Text)
│  ├─ status (Array) ... unchanged
│  ├─ statistics (Array, empty)                             ← created
│  ├─ addons (Array, empty)                                 ← created
│  └─ menu (Map)                                            ← created
│     └─ status (Array) = ["Memory"]                        ← derived
├─ maxinterval = Scalar "1" (Number)                        ← derived
├─ rrd (Array) = [dynamic[0]]                               ← derived reference
└─ counter (Array) ... unchanged
```

The resulting `Tree` is the configuration the daemon consumes. The loader does
not retain whether a value came from the files or from a default: `daemon.port`
is simply `"8888"`. Configured values that are present and truthy are kept; for
instance an explicit `daemon.port=9999` would remain `"9999"`, while a
legacy-falsy `daemon.port=0` would be replaced by `"8888"`.

Later, when the configuration is used, the static source is collected once to
produce `data.memory_total` (for example `16000` MB), and the dynamic source is
collected on its interval to produce `data.memory_used` (for example `8187.5`
MB), which the web status line then formats.
