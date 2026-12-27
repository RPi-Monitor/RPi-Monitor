# Configuration

The configuration block lives in `crates/rpimonitord/src/config/` and is split
into three modules: `loader`, `tree` and `dumper`. The module is compiled into
`rpimonitord`.

## How does it work

Loading and resolution form a two-stage process centred on a single data
structure, the configuration `Tree`. The same `Tree` can then be rendered as
canonical JSON for `-s`.

<figure>
<img src="images/configuration-flow.drawio.png" alt="Configuration flow from legacy .conf files through the Loader and Tree modules to the resolved configuration">
<figcaption>Configuration flow from legacy <code>.conf</code> files to the resolved configuration</figcaption>
</figure>

### Loading files

`loader::load_files` reads one or more legacy `.conf` files, including files
referenced with `include=`. The files are processed in queue order; malformed
lines, missing or invalid includes, include cycles and shape conflicts stop the
load at the first error.

The loader parses dotted keys and one-based array indices, remaps the legacy
indexed namespaces (`addons`, `static`, `dynamic`, and `status`/`statistics`
content entries), keeps sparse arrays, and records the source file and line of
each value. It builds a `Tree` through the tree shape and slot operations. When
a key requires a map or array under an existing slot, the loader reuses a
container of the expected kind, creates a missing container, or replaces a
legacy-falsy scalar (`""` or `"0"`); any other shape conflict stops the load.

The loader also owns the legacy value semantics used to evaluate configuration
values. Under those rules, `undef`, `""` and `"0"` are falsy, while `"00"`,
non-empty scalars and containers are truthy. The loader uses these rules when
it applies defaults and derived fields, without rewriting loaded values, so
literal values such as `"0"` remain available where they are meaningful.

The result is a `LoadOutcome` containing the `Tree` and a list of `LoadEvent`
values. On success the list is empty; on failure it holds the first localized
event and the tree built so far.

### The configuration tree

`tree::Tree` is the format-independent ordered configuration representation. It
stores maps that preserve insertion order, sparse arrays, text or numeric
scalars, `undef`, and shared nodes. Each node can carry a `Loc` origin and has a
shape (`Map`, `Array`, `Scalar`, `Undef`). It exposes generic structural
operations through `ChildSlot` and `ContainerKind`, including slot reads and
writes, container allocation, and parent-shape validation. The tree carries no
file-format or resolution policy.

### Resolving the configuration

Resolution is performed by `loader::resolve`. It takes a `Tree` and a
`ResolveContext` (the version string and the host accounts used for
`daemon.uid`/`daemon.gid`) and returns the resolved `Tree`. Resolution logic
lives in `loader.rs`; there is no separate resolver module. Resolution is pure
and has no I/O.

The loader owns the documented defaults and derived fields. Defaults apply to
`daemon`, `snmpagent` and `web.page`, replacing only absent values or values
that are legacy-falsy (`undef`, `""` and `"0"`); other configured values are
preserved. The loader also derives the root `version`, `daemon.uid` and
`daemon.gid`, the web menu labels, default dynamic intervals and canonical
integer display, the root `maxinterval` from the LCM of dynamic intervals, and
the root `rrd` index of configured entries. It mutates the tree in place through
the generic tree operations.

The resolved configuration is the `Tree` itself: there is no `Effective`
wrapper type and no resolution report. Once resolution has run, a defaulted
value and an explicitly configured value are indistinguishable in the tree.

Validation remains the responsibility of the layer that owns the setting.
The loader reports lexical and structural errors it can detect while reading
configuration, with their source location; constraints that depend on how a
consumer uses a value (for example an out-of-range port) are reported by that
consumer.

### Rendering the configuration

`dumper::render(&Tree) -> Result<String, DumperError>` serializes any
configuration `Tree` as pretty-printed JSON. Map entries and array items keep
their tree order, scalars are rendered as JSON strings, `undef` and sparse array
holes become `null`, and empty maps and arrays become `{}` and `[]`. Shared
nodes are expanded at each occurrence.

The renderer is pure and has no I/O: it returns the JSON text and a
`DumperError` on serialization failure, and never writes to stdout, logs or
files. It does not apply defaults or interpret configuration values; it renders
whatever tree it is given. The e2e harness converts the Perl reference's
`Data::Dumper` output into the same canonical JSON structure and compares the
loaded trees.

The `rpimonitord` binary wires the show workflow through the `show` module:
`cli` parses the legacy command-line options and applies command-line daemon
options that are not set by the files; `show` loads the configuration files (or
the two default files when no `-c` is given), resolves defaults and derived
fields, renders the effective tree as JSON to stdout, writes `loglevel = <n>`
to stderr, and exits successfully. Load errors are reported with their location
and exit non-zero without printing a dump. Verbose debug output and the
`-l`/`-k`/`-b` logfile rules remain in the CLI/show layer.

### Types and relationships

<figure>
<img src="images/configuration-uml.drawio.png" alt="UML class view of the current configuration block">
<figcaption>UML class view of the current configuration block</figcaption>
</figure>

- The `Loader` module creates a `LoadOutcome` and, through `loader::resolve`,
  returns the resolved `Tree`. It owns the legacy value semantics and the
  RPi-Monitor resolution rules.
- A `LoadOutcome` owns a `Tree` and contains `LoadEvent` values, each with a
  kind, optional source location and message.
- The `dumper` module owns the JSON dump format. `render(&Tree) -> Result<String, DumperError>`
  is a pure function that returns the serialized tree and performs no output.
- `Tree` is the only configuration type, shared by loading, resolution and
  rendering.
- `main.rs` keeps the entry point; `cli.rs` parses options and applies
  command-line daemon overrides, while `show.rs` chains loading, resolution and
  rendering for `-s`/`--show`: it runs `loader::load_files`, applies the CLI
  overrides through `cli`, runs `loader::resolve` and passes the resulting tree
  to `dumper::render`.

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
