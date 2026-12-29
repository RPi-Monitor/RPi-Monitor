# Configuration

The configuration block lives in `crates/rpimonitord/src/config/` and is split
into `loader`, `tree`, `dumper`, `contribution`, `check` and `diagnostic`. The
module is compiled into `rpimonitord`. Module-owned defaults and validation
rules live under `crates/rpimonitord/src/modules/`.

This chapter documents the current implementation. Cargo features and
disabled-feature gating remain part of the target architecture; see
[Feature-owned configuration contributions](target-architecture.md#feature-owned-configuration-contributions).

## How does it work

Loading, resolution, strict validation and rendering form a process centred on
a single data structure, the configuration `Tree`.

<figure>
<img src="images/configuration-flow.drawio.png" alt="Configuration flow from legacy .conf files through the Loader, Tree, configuration contributions and checker to the Dumper and rendered JSON">
<figcaption>Configuration flow from legacy <code>.conf</code> files through loading, registry-driven resolution and strict validation to the rendered JSON</figcaption>
</figure>

`loader::load_files` reads the legacy `.conf` files, including files referenced
with `include=`, remaps the legacy indexed namespaces and builds an ordered
`Tree` that records the source file and line of each value. Malformed lines,
missing or invalid includes, include cycles and shape conflicts stop the load
at the first error; `LoadOutcome` carries the `Tree` and the first localized
`LoadEvent`.

The `tree` module provides the format-independent ordered `Tree` shared by all
stages: ordered maps, sparse arrays, text or numeric scalars, `undef`,
shared nodes and per-node source locations. It carries no file-format or
resolution policy.

`loader::resolve(tree, context, registry)` takes the `Tree`, a
`ResolveContext` (the version string and host accounts) and a
`ConfigRegistry`. It applies defaults and derived fields from each registered
`ConfigContribution` in registry order, mutates the tree in place and returns
the resolved `Tree`. The core contribution owns `daemon.*` defaults, account
identifiers, dynamic intervals, `maxinterval` and `version`; `status` owns
`web.*` defaults, derived `web.menu` and content containers; `snmp` owns
`snmpagent.*` defaults; `rrd` owns the root `rrd` index. Defaults replace only
absent or legacy-falsy values (`undef`, `""` and `"0"`). Resolution is pure and
performs no I/O. The resolved configuration is the `Tree` itself: there is no
wrapper type and no resolution report.

`check(&Tree, &ConfigRegistry)` runs the read-only strict checkers of the
registered contributions in the same fixed order and stops at the first error,
returning `Verdict::Valid` or `Verdict::Invalid(Diagnostic)`. The checker
performs no printing, logging, mutation, file creation or process exit.
Contributions validate their owned keys: core validates documented `daemon.*`
settings and `static.N`/`dynamic.N` entries (`name` syntax and global
uniqueness, `regexp` compilation, dynamic `interval`, and presence/shape
tolerance for legacy `source`, `regexp` and `default`); `snmp` validates
`snmpagent.*`; `rrd` validates per-entry `rrd`, `min` and `max`. Unknown keys,
`data.*` references and post-process expressions remain opaque to this
checker. `LoadEvent` converts to `Diagnostic`, and `diagnostic::render` is the
separate text formatter (`path:line: error: message` or
`command line: error: message`), while a primary open failure keeps its legacy
message. The checker is not yet called by the CLI entry points.

`dumper::render(&Tree)` serializes any `Tree` as pretty-printed JSON. It
preserves map and array order, renders scalars as JSON strings, renders `undef`
and sparse array holes as `null`, and expands shared nodes at each occurrence.
The renderer is pure, performs no I/O and does not apply defaults or interpret
values. The `show` module currently chains loading, command-line overrides,
resolution through the registry and rendering for `-s`/`--show`.

### Types and relationships

<figure>
<img src="images/configuration-uml.drawio.png" alt="UML class view of the current configuration block">
<figcaption>UML class view of the current configuration block</figcaption>
</figure>

- The `Loader` module creates a `LoadOutcome` and, through `loader::resolve`,
  applies defaults from the registry and returns the same `Tree` type. It owns
  file parsing, include resolution and the legacy value semantics.
- A `LoadOutcome` owns a `Tree` and contains `LoadEvent` values, each with a
  kind, optional source location and message.
- `ConfigContribution` defines `apply_defaults` and read-only `validate`
  methods; `ConfigRegistry` holds the explicit static list built in
  `modules/mod.rs` (core, status, snmp, rrd in that order).
- `check` owns ordered read-only validation and `Verdict`; `Diagnostic` carries
  severity, a stable code, a message and either `File(Loc)` or
  `CommandLine` provenance, and `diagnostic::render` formats it as text.
- The `dumper` module owns the JSON dump format.
  `render(&Tree) -> Result<String, DumperError>` is a pure function that
  returns the serialized tree and performs no output.
- `Tree` is the only configuration type, shared by loading, resolution,
  validation and rendering.
- `main.rs` keeps the entry point; `cli.rs` parses options and applies
  command-line daemon overrides, while `show.rs` chains loading, CLI overrides,
  registry resolution and rendering for `-s`/`--show`.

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

The loader parses the files, remaps the legacy indices (`static.1` → `[0]`,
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

#### Step 2: resolving (`loader::resolve`)

The same `Tree` is mutated in place by the registry's contributions and
returned. Defaults and derived fields are now present:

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

#### Step 3: strict validation (`check` and `diagnostic::render`)

After resolution, `check(&tree, &registry)` runs each registered contribution
in registry order and returns a `Verdict`. On the first invalid value it stops
and returns a `Diagnostic` whose location is the original file `Loc` when the
value came from a configuration file, or `DiagnosticLocation::CommandLine` when
the value has no file origin (for example a CLI override). For example, an
invalid `daemon.port` loaded from `daemon.conf` at line 4 formats as
`daemon.conf:4: error: daemon.port must be between 1 and 65535`. Loader
failures are converted through `From<LoadEvent>` so structural errors use the
same diagnostic type and formatter.

Later, when the configuration is used, the static source is collected once to
produce `data.memory_total` (for example `16000` MB), and the dynamic source is
collected on its interval to produce `data.memory_used` (for example `8187.5`
MB), which the web status line then formats.
