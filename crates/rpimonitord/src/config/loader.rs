use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use super::tree::{
    ChildSlot, ContainerKind, Loc, NodeId, NodeView, ScalarDisplay, Tree, TreeError,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoadEventKind {
    OpenFailed,
    MissingInclude,
    InvalidIncludeTarget,
    IncludeCycle,
    MalformedLine,
    MalformedKey,
    ShapeConflict,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadEvent {
    pub kind: LoadEventKind,
    pub loc: Option<Loc>,
    pub message: String,
}

impl fmt::Display for LoadEvent {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.loc {
            Some(loc) => write!(formatter, "{}: {}", loc, self.message),
            None => write!(formatter, "{}", self.message),
        }
    }
}

/// Result of loading configuration files.
///
/// On failure the loader stops at the first open, inclusion or structural
/// error; `events` then contains that single localized event and `tree` holds
/// the partial configuration built so far.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadOutcome {
    pub tree: Tree,
    pub events: Vec<LoadEvent>,
}

impl LoadOutcome {
    pub fn is_ok(&self) -> bool {
        self.events.is_empty()
    }
}

struct PendingFile {
    path: PathBuf,
    display_path: String,
    ancestors: Vec<PathBuf>,
    included_from: Option<Loc>,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RemapScope {
    page: usize,
    namespace: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct RemapKey {
    scope: RemapScope,
    source_index: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Segment {
    Key(String),
    Index { raw: String, index: usize },
}

impl Segment {
    fn raw(&self) -> &str {
        match self {
            Segment::Key(key) => key,
            Segment::Index { raw, .. } => raw,
        }
    }

    fn is_index(&self) -> bool {
        matches!(self, Segment::Index { .. })
    }
}

struct FileContext<'a> {
    tree: &'a mut Tree,
    counters: &'a mut HashMap<RemapScope, usize>,
    remapped: HashMap<RemapKey, usize>,
}

impl FileContext<'_> {
    fn assign_line(
        &mut self,
        segments: &[Segment],
        value: &str,
        loc: &Loc,
    ) -> Result<(), LoadEvent> {
        debug_assert!(
            !segments.is_empty(),
            "parse_key never returns an empty path"
        );
        let mut node = self.tree.root();
        let mut namespace: Option<String> = None;
        let mut previous_segment: Option<String> = None;
        let mut page = 0usize;

        for (index, current) in segments.iter().enumerate() {
            if index + 1 == segments.len() {
                return assign_final(self.tree, node, current, value, loc);
            }
            let next = &segments[index + 1];
            let current_raw = current.raw();

            if namespace.is_none() {
                namespace = Some(current_raw.to_string());
            }
            if matches!(namespace.as_deref(), Some("alert") | Some("web")) {
                namespace = Some(current_raw.to_string());
            }

            node = if next.is_index() {
                match current {
                    Segment::Index { index, .. } => ensure_index_container(
                        self.tree,
                        node,
                        index - 1,
                        ContainerKind::Array,
                        loc,
                    )?,
                    Segment::Key(key) => {
                        ensure_child_container(self.tree, node, key, ContainerKind::Array, loc)?
                    }
                }
            } else {
                match current {
                    Segment::Index { raw, index } => {
                        let source_index = *index;
                        if matches!(
                            previous_segment.as_deref(),
                            Some("status") | Some("statistics")
                        ) {
                            page = source_index;
                        }
                        let namespace_name = namespace.as_deref().unwrap_or("");
                        let mapped_index =
                            if should_remap_index(namespace_name, previous_segment.as_deref()) {
                                self.remap_index(page, namespace_name, raw, loc)?
                            } else {
                                source_index
                            };
                        ensure_index_container(
                            self.tree,
                            node,
                            mapped_index - 1,
                            ContainerKind::Map,
                            loc,
                        )?
                    }
                    Segment::Key(key) => {
                        ensure_child_container(self.tree, node, key, ContainerKind::Map, loc)?
                    }
                }
            };

            previous_segment = Some(current_raw.to_string());
        }

        Ok(())
    }

    fn remap_index(
        &mut self,
        page: usize,
        namespace: &str,
        source_index: &str,
        loc: &Loc,
    ) -> Result<usize, LoadEvent> {
        let scope = RemapScope {
            page,
            namespace: namespace.to_string(),
        };
        let key = RemapKey {
            scope: scope.clone(),
            source_index: source_index.to_string(),
        };
        if let Some(existing) = self.remapped.get(&key) {
            return Ok(*existing);
        }

        let mapped_index = {
            let counter = self.counters.entry(scope).or_insert(0);
            *counter += 1;
            *counter
        };
        self.remapped.insert(key, mapped_index);
        // Legacy exposes these counters in the dumped configuration as a
        // sparse numeric array indexed by page.
        update_counter_tree(self.tree, page, namespace, mapped_index, loc)?;
        Ok(mapped_index)
    }
}

/// Load one or more legacy configuration files, including referenced files.
///
/// The loader stops at the first structural or include error and returns the
/// partial tree together with that localized event.
pub fn load_files<I, P>(files: I) -> LoadOutcome
where
    I: IntoIterator<Item = P>,
    P: AsRef<Path>,
{
    let mut tree = Tree::new();
    let mut queue = VecDeque::new();
    for path in files {
        let path = path.as_ref().to_path_buf();
        let display_path = path.to_string_lossy().into_owned();
        let ancestors = fs::canonicalize(&path)
            .map(|canonical| vec![canonical])
            .unwrap_or_default();
        queue.push_back(PendingFile {
            path,
            display_path,
            ancestors,
            included_from: None,
        });
    }

    let mut counters = HashMap::new();
    while let Some(item) = queue.pop_front() {
        let bytes = match fs::read(&item.path) {
            Ok(bytes) => bytes,
            Err(error) => {
                let event = LoadEvent {
                    kind: LoadEventKind::OpenFailed,
                    loc: item.included_from,
                    message: format!(
                        "Error while openning configuration file \"{}\" because {}",
                        item.display_path, error
                    ),
                };
                return LoadOutcome {
                    tree,
                    events: vec![event],
                };
            }
        };
        let content = String::from_utf8_lossy(&bytes);
        if let Err(event) = load_file_content(
            &mut tree,
            &mut counters,
            &item,
            content.as_ref(),
            &mut queue,
        ) {
            return LoadOutcome {
                tree,
                events: vec![event],
            };
        }
    }

    LoadOutcome {
        tree,
        events: Vec::new(),
    }
}

fn load_file_content(
    tree: &mut Tree,
    counters: &mut HashMap<RemapScope, usize>,
    item: &PendingFile,
    content: &str,
    queue: &mut VecDeque<PendingFile>,
) -> Result<(), LoadEvent> {
    let mut context = FileContext {
        tree,
        counters,
        remapped: HashMap::new(),
    };
    for (zero_index, line) in content.lines().enumerate() {
        let loc = Loc {
            file: item.display_path.clone(),
            line: zero_index + 1,
        };
        if is_ignored_line(line) {
            continue;
        }
        if let Some(include_path) = line.strip_prefix("include=") {
            handle_include(item, include_path, &loc, queue)?;
            continue;
        }
        let Some(equals) = line.find('=') else {
            return Err(LoadEvent {
                kind: LoadEventKind::MalformedLine,
                loc: Some(loc),
                message: "malformed configuration line: missing '='".to_string(),
            });
        };
        let key = &line[..equals];
        let value = &line[equals + 1..];
        let segments = parse_key(key, &loc)?;
        context.assign_line(&segments, value, &loc)?;
    }
    Ok(())
}

fn is_ignored_line(line: &str) -> bool {
    line.trim().is_empty() || line.trim_start().starts_with('#')
}

fn handle_include(
    current: &PendingFile,
    include_path: &str,
    loc: &Loc,
    queue: &mut VecDeque<PendingFile>,
) -> Result<(), LoadEvent> {
    let path = PathBuf::from(include_path);
    match fs::metadata(&path) {
        Ok(metadata) if metadata.is_file() => {}
        Ok(_) => {
            return Err(LoadEvent {
                kind: LoadEventKind::InvalidIncludeTarget,
                loc: Some(loc.clone()),
                message: format!(
                    "included configuration file \"{}\" is not a regular file",
                    include_path
                ),
            });
        }
        Err(error) if error.kind() == ErrorKind::NotFound => {
            return Err(LoadEvent {
                kind: LoadEventKind::MissingInclude,
                loc: Some(loc.clone()),
                message: format!(
                    "included configuration file \"{}\" does not exist",
                    include_path
                ),
            });
        }
        Err(error) => {
            return Err(LoadEvent {
                kind: LoadEventKind::InvalidIncludeTarget,
                loc: Some(loc.clone()),
                message: format!(
                    "included configuration file \"{}\" cannot be accessed because {}",
                    include_path, error
                ),
            });
        }
    }

    let canonical = fs::canonicalize(&path).ok();
    if let Some(canonical) = &canonical {
        if current
            .ancestors
            .iter()
            .any(|ancestor| ancestor == canonical)
        {
            return Err(LoadEvent {
                kind: LoadEventKind::IncludeCycle,
                loc: Some(loc.clone()),
                message: format!("include cycle detected for \"{}\"", include_path),
            });
        }
    }

    let mut ancestors = current.ancestors.clone();
    if let Some(canonical) = canonical {
        ancestors.push(canonical);
    }
    queue.push_back(PendingFile {
        path,
        display_path: include_path.to_string(),
        ancestors,
        included_from: Some(loc.clone()),
    });
    Ok(())
}

fn parse_key(key: &str, loc: &Loc) -> Result<Vec<Segment>, LoadEvent> {
    if key.is_empty() {
        return Err(LoadEvent {
            kind: LoadEventKind::MalformedKey,
            loc: Some(loc.clone()),
            message: "empty configuration key".to_string(),
        });
    }
    if key
        .split('.')
        .any(|part| part.is_empty() || part.chars().any(char::is_whitespace))
    {
        return Err(LoadEvent {
            kind: LoadEventKind::MalformedKey,
            loc: Some(loc.clone()),
            message: format!("malformed configuration key '{}'", key),
        });
    }

    let mut segments = Vec::new();
    for part in key.split('.') {
        if part.bytes().all(|byte| byte.is_ascii_digit()) {
            let index = part.parse::<usize>().map_err(|_| LoadEvent {
                kind: LoadEventKind::MalformedKey,
                loc: Some(loc.clone()),
                message: format!(
                    "malformed configuration key '{}': invalid array index '{}'",
                    key, part
                ),
            })?;
            if index == 0 {
                return Err(LoadEvent {
                    kind: LoadEventKind::MalformedKey,
                    loc: Some(loc.clone()),
                    message: format!(
                        "malformed configuration key '{}': array indices start at 1",
                        key
                    ),
                });
            }
            segments.push(Segment::Index {
                raw: part.to_string(),
                index,
            });
        } else {
            segments.push(Segment::Key(part.to_string()));
        }
    }
    Ok(segments)
}

fn should_remap_index(namespace: &str, previous_segment: Option<&str>) -> bool {
    matches!(namespace, "addons" | "static" | "dynamic")
        || (matches!(namespace, "status" | "statistics") && previous_segment == Some("content"))
}

fn ensure_child_container(
    tree: &mut Tree,
    parent: NodeId,
    key: &str,
    kind: ContainerKind,
    loc: &Loc,
) -> Result<NodeId, LoadEvent> {
    let slot = ChildSlot::map_key(parent, key);
    prepare_container(tree, &slot, kind, loc)
}

fn ensure_index_container(
    tree: &mut Tree,
    array: NodeId,
    index: usize,
    kind: ContainerKind,
    loc: &Loc,
) -> Result<NodeId, LoadEvent> {
    let slot = ChildSlot::array_index(array, index);
    prepare_container(tree, &slot, kind, loc)
}

fn prepare_container(
    tree: &mut Tree,
    slot: &ChildSlot,
    kind: ContainerKind,
    loc: &Loc,
) -> Result<NodeId, LoadEvent> {
    if let Err(error) = tree.validate_slot_parent(slot) {
        return match error {
            TreeError::SlotParent { found, .. } => Err(shape_conflict(
                slot.to_string(),
                kind.name(),
                found.name(),
                loc,
            )),
            error => Err(tree_failure(error, loc)),
        };
    }
    if let Some(existing) = tree.slot_get(slot) {
        let existing_shape = tree
            .shape(existing)
            .ok_or_else(|| tree_failure(TreeError::InvalidNode(existing), loc))?;
        if existing_shape == kind.shape() {
            return Ok(existing);
        }
        if !is_legacy_falsy_scalar(tree, existing) {
            return Err(shape_conflict(
                slot.to_string(),
                kind.name(),
                existing_shape.name(),
                loc,
            ));
        }
    }
    let container = tree.alloc_container(kind, Some(loc.clone()));
    tree.slot_set(slot, container)
        .map_err(|error| slot_failure(error, loc))?;
    Ok(container)
}

fn is_legacy_falsy_scalar(tree: &Tree, id: NodeId) -> bool {
    tree.scalar_text(id)
        .is_some_and(|text| text.is_empty() || text == "0")
}

fn assign_final(
    tree: &mut Tree,
    parent: NodeId,
    segment: &Segment,
    value: &str,
    loc: &Loc,
) -> Result<(), LoadEvent> {
    let slot = match segment {
        Segment::Key(key) => ChildSlot::map_key(parent, key.as_str()),
        Segment::Index { index, .. } => ChildSlot::array_index(parent, index - 1),
    };
    tree.slot_set_scalar(
        &slot,
        value.to_string(),
        ScalarDisplay::Text,
        Some(loc.clone()),
    )
    .map_err(|error| slot_failure(error, loc))?;
    Ok(())
}

fn update_counter_tree(
    tree: &mut Tree,
    page: usize,
    namespace: &str,
    count: usize,
    loc: &Loc,
) -> Result<(), LoadEvent> {
    let root = tree.root();
    let counter_array = ensure_child_container(tree, root, "counter", ContainerKind::Array, loc)?;
    let page_map = ensure_index_container(tree, counter_array, page, ContainerKind::Map, loc)?;
    let scalar = tree.alloc_scalar(count.to_string(), ScalarDisplay::Number, None);
    tree.map_insert(page_map, namespace, scalar)
        .map_err(|error| tree_failure(error, loc))?;
    Ok(())
}

fn shape_conflict(context: String, expected: &str, found: &str, loc: &Loc) -> LoadEvent {
    LoadEvent {
        kind: LoadEventKind::ShapeConflict,
        loc: Some(loc.clone()),
        message: format!(
            "conflicting configuration shape for {}: expected {} but found {}",
            context, expected, found
        ),
    }
}

fn slot_failure(error: TreeError, loc: &Loc) -> LoadEvent {
    match error {
        TreeError::SlotParent {
            slot,
            expected,
            found,
        } => shape_conflict(slot.to_string(), expected.name(), found.name(), loc),
        error => tree_failure(error, loc),
    }
}

fn tree_failure(error: TreeError, loc: &Loc) -> LoadEvent {
    LoadEvent {
        kind: LoadEventKind::ShapeConflict,
        loc: Some(loc.clone()),
        message: error.to_string(),
    }
}

/// Legacy truthiness: only `undef`, `""` and `"0"` are falsy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Truthiness {
    Falsy,
    Truthy,
}

const DAEMON_DEFAULTS: [(&str, &str, ScalarDisplay); 14] = [
    ("user", "pi", ScalarDisplay::Text),
    ("group", "pi", ScalarDisplay::Text),
    ("addr", "0.0.0.0", ScalarDisplay::Text),
    ("port", "8888", ScalarDisplay::Number),
    ("noserver", "0", ScalarDisplay::Number),
    ("readonly", "0", ScalarDisplay::Number),
    ("delay", "10", ScalarDisplay::Number),
    ("defaultinterval", "1", ScalarDisplay::Number),
    ("timeout", "5", ScalarDisplay::Number),
    ("loglevel", "0", ScalarDisplay::Number),
    ("sharedmemkey", "20130906", ScalarDisplay::Number),
    ("webroot", "/usr/share/rpimonitor/web", ScalarDisplay::Text),
    ("datastore", "/var/lib/rpimonitor", ScalarDisplay::Text),
    ("logfile", "/dev/null", ScalarDisplay::Text),
];

const SNMP_DEFAULTS: [(&str, &str, ScalarDisplay); 10] = [
    ("rootoid", ".1.3.6.1.4.1", ScalarDisplay::Text),
    ("enterpriseoid", "54321", ScalarDisplay::Number),
    ("rpimonitoroid", "42", ScalarDisplay::Number),
    ("mibname", "RPIMONITOR-MIB", ScalarDisplay::Text),
    ("lastupdate", "201802030000Z", ScalarDisplay::Text),
    ("moduleidentity", "rpi-experiences", ScalarDisplay::Text),
    ("organisation", "RPi-Monitor", ScalarDisplay::Text),
    (
        "contactionfo",
        "http://rpi-experiences.blogspot.fr/",
        ScalarDisplay::Text,
    ),
    ("description", "description", ScalarDisplay::Text),
    ("revision", "201802030000Z", ScalarDisplay::Text),
];

const PAGE_DEFAULTS: [(&str, &str); 3] = [
    ("icon", "img/logo.png"),
    ("menutitle", "'RPi-Monitor  <sub>('+data.hostname+')</sub>'"),
    ("pagetitle", "'RPi-Monitor ('+data.hostname+')'"),
];

/// Local OS account names mapped to numeric identifiers.
///
/// The resolver never reads the system account database itself; callers supply
/// the entries resolved from the host so resolution stays pure and testable.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Accounts {
    users: HashMap<String, u32>,
    groups: HashMap<String, u32>,
}

impl Accounts {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a user name for `daemon.uid` resolution.
    pub fn insert_user(&mut self, name: impl Into<String>, uid: u32) {
        self.users.insert(name.into(), uid);
    }

    /// Register a group name for `daemon.gid` resolution.
    pub fn insert_group(&mut self, name: impl Into<String>, gid: u32) {
        self.groups.insert(name.into(), gid);
    }

    /// Return the numeric UID registered for `user`, if any.
    pub fn uid(&self, user: &str) -> Option<u32> {
        self.users.get(user).copied()
    }

    /// Return the numeric GID registered for `group`, if any.
    pub fn gid(&self, group: &str) -> Option<u32> {
        self.groups.get(group).copied()
    }
}

/// Non-I/O inputs required to resolve the configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolveContext {
    /// Legacy `localtime()` value stored in the root `version` field.
    pub version: String,
    /// Host account lookup used for `daemon.uid` and `daemon.gid`.
    pub accounts: Accounts,
}

impl ResolveContext {
    /// Create a context whose `version` is the legacy `localtime()` string.
    pub fn new(version: impl Into<String>) -> Self {
        Self {
            version: version.into(),
            accounts: Accounts::new(),
        }
    }
}

/// Apply legacy defaults and derived fields to a loaded configuration tree.
///
/// Defaults only replace absent or legacy-falsy scalar values (`""` and `"0"`).
/// Other invalid values are preserved for the strict checker. Account lookups
/// and the version string come from `context`, so this function performs no
/// I/O and produces no output. The tree is mutated in place and returned.
pub fn resolve(mut tree: Tree, context: &ResolveContext) -> Tree {
    let root = tree.root();

    set_map_scalar(
        &mut tree,
        root,
        "version",
        &context.version,
        ScalarDisplay::Text,
    );

    if let Some(daemon) = ensure_child(&mut tree, root, "daemon", ContainerKind::Map) {
        apply_defaults(&mut tree, daemon, &DAEMON_DEFAULTS);
        resolve_identity(&mut tree, daemon, &context.accounts);
    }

    if let Some(snmp) = ensure_child(&mut tree, root, "snmpagent", ContainerKind::Map) {
        apply_defaults(&mut tree, snmp, &SNMP_DEFAULTS);
    }

    if let Some(web) = ensure_child(&mut tree, root, "web", ContainerKind::Map) {
        if let Some(page) = ensure_child(&mut tree, web, "page", ContainerKind::Map) {
            for (key, value) in PAGE_DEFAULTS {
                apply_scalar_default(&mut tree, page, key, value, ScalarDisplay::Text);
            }
        }
        let status = ensure_child(&mut tree, web, "status", ContainerKind::Array);
        let statistics = ensure_child(&mut tree, web, "statistics", ContainerKind::Array);
        let addons = ensure_child(&mut tree, web, "addons", ContainerKind::Array);
        build_menu(&mut tree, web, status, statistics, addons);
    }

    resolve_dynamics(&mut tree, root);
    resolve_rrd_index(&mut tree, root);

    tree
}

fn set_map_scalar(tree: &mut Tree, map: NodeId, key: &str, text: &str, display: ScalarDisplay) {
    let value = tree.alloc_scalar(text.to_string(), display, None);
    insert_map_value(tree, map, key, value);
}

fn insert_map_value(tree: &mut Tree, map: NodeId, key: &str, value: NodeId) {
    // Invariant: callers pass the root or nodes checked by `ensure_child`, so
    // every mutation targets a map node that exists in the same tree.
    let result = tree.map_insert(map, key, value);
    debug_assert!(
        result.is_ok(),
        "resolved configuration map {map} must accept key '{key}'"
    );
}

fn set_array_value(tree: &mut Tree, array: NodeId, index: usize, value: NodeId) {
    // Invariant: callers pass arrays obtained from the same tree.
    let result = tree.array_set(array, index, value);
    debug_assert!(
        result.is_ok(),
        "resolved configuration array {array} must accept index {index}"
    );
}

fn apply_defaults(tree: &mut Tree, map: NodeId, defaults: &[(&str, &str, ScalarDisplay)]) {
    for &(key, value, display) in defaults {
        apply_scalar_default(tree, map, key, value, display);
    }
}

fn apply_scalar_default(
    tree: &mut Tree,
    map: NodeId,
    key: &str,
    value: &str,
    display: ScalarDisplay,
) {
    if let Some(existing) = tree.map_get(map, key) {
        if !is_falsy_node(tree, existing) {
            return;
        }
    }
    set_map_scalar(tree, map, key, value, display);
}

fn is_falsy_node(tree: &Tree, id: NodeId) -> bool {
    matches!(legacy_truthiness(tree, id), Some(Truthiness::Falsy))
}

fn legacy_truthiness(tree: &Tree, id: NodeId) -> Option<Truthiness> {
    Some(match tree.view(id)? {
        NodeView::Map(_) | NodeView::Array(_) => Truthiness::Truthy,
        NodeView::Undef => Truthiness::Falsy,
        NodeView::Scalar(scalar) if is_legacy_falsy_text(scalar.text) => Truthiness::Falsy,
        NodeView::Scalar(_) => Truthiness::Truthy,
    })
}

fn is_legacy_falsy_text(text: &str) -> bool {
    text.is_empty() || text == "0"
}

fn is_truthy_node(tree: &Tree, id: NodeId) -> bool {
    matches!(legacy_truthiness(tree, id), Some(Truthiness::Truthy))
}

fn ensure_child(tree: &mut Tree, parent: NodeId, key: &str, kind: ContainerKind) -> Option<NodeId> {
    let slot = ChildSlot::map_key(parent, key);
    if let Some(existing) = tree.slot_get(&slot) {
        return (tree.shape(existing) == Some(kind.shape())).then_some(existing);
    }
    // Invariant: callers only address the root or containers previously
    // checked by `ensure_child`.
    let validation = tree.validate_slot_parent(&slot);
    debug_assert!(
        validation.is_ok(),
        "resolved configuration container {parent} must accept child '{key}'"
    );
    validation.ok()?;
    let container = tree.alloc_container(kind, None);
    let result = tree.slot_set(&slot, container);
    debug_assert!(
        result.is_ok(),
        "resolved configuration container {parent} must accept child '{key}'"
    );
    result.ok().map(|_| container)
}

fn build_menu(
    tree: &mut Tree,
    web: NodeId,
    status: Option<NodeId>,
    statistics: Option<NodeId>,
    addons: Option<NodeId>,
) {
    let status_labels = menu_labels(tree, status, Some("Status"));
    let statistics_labels = menu_labels(tree, statistics, Some("Statistics"));
    let addon_labels = menu_labels(tree, addons, None);

    for label in status_labels {
        append_menu_label(tree, web, "status", &label);
    }
    for label in statistics_labels {
        append_menu_label(tree, web, "statistics", &label);
    }
    for label in addon_labels {
        append_menu_label(tree, web, "addons", &label);
    }
}

fn menu_labels(tree: &Tree, array: Option<NodeId>, fallback: Option<&str>) -> Vec<String> {
    let Some(array) = array else {
        return Vec::new();
    };
    let len = tree.array_len(array).unwrap_or(0);
    let mut labels = Vec::new();
    for index in 0..len {
        let title = tree
            .array_get(array, index)
            .filter(|entry| tree.is_map(*entry))
            .and_then(|entry| truthy_scalar_text(tree, entry, "title"));
        if let Some(title) = title {
            labels.push(title);
        } else if let Some(fallback) = fallback {
            labels.push(fallback.to_string());
        }
    }
    labels
}

fn truthy_scalar_text(tree: &Tree, map: NodeId, key: &str) -> Option<String> {
    let id = tree.map_get(map, key)?;
    if !matches!(legacy_truthiness(tree, id), Some(Truthiness::Truthy)) {
        return None;
    }
    tree.scalar_text(id).map(str::to_string)
}

fn append_menu_label(tree: &mut Tree, web: NodeId, category: &str, label: &str) {
    let Some(menu) = ensure_child(tree, web, "menu", ContainerKind::Map) else {
        return;
    };
    let Some(array) = ensure_child(tree, menu, category, ContainerKind::Array) else {
        return;
    };
    let index = tree.array_len(array).unwrap_or(0);
    let value = tree.alloc_scalar(label.to_string(), ScalarDisplay::Text, None);
    set_array_value(tree, array, index, value);
}

fn resolve_dynamics(tree: &mut Tree, root: NodeId) {
    let (default_text, default_display) = {
        let daemon = tree.map_get(root, "daemon");
        let scalar = daemon
            .and_then(|id| tree.map_get(id, "defaultinterval"))
            .and_then(|id| tree.scalar(id));
        match scalar {
            Some(scalar) => (scalar.text.to_string(), scalar.display),
            None => ("1".to_string(), ScalarDisplay::Number),
        }
    };

    let max_interval = resolve_dynamic_intervals(tree, root, &default_text, default_display);
    set_map_scalar(
        tree,
        root,
        "maxinterval",
        &max_interval.to_string(),
        ScalarDisplay::Number,
    );
}

fn resolve_dynamic_intervals(
    tree: &mut Tree,
    root: NodeId,
    default_text: &str,
    default_display: ScalarDisplay,
) -> u128 {
    let mut max_interval: u128 = 1;
    let Some(dynamic) = ensure_child(tree, root, "dynamic", ContainerKind::Array) else {
        return max_interval;
    };
    let len = tree.array_len(dynamic).unwrap_or(0);
    for index in 0..len {
        let Some(entry) = tree.array_get(dynamic, index) else {
            continue;
        };
        if !tree.is_map(entry) {
            continue;
        }
        resolve_dynamic_interval(tree, entry, default_text, default_display);
        let interval = tree
            .map_get(entry, "interval")
            .and_then(|id| tree.scalar_text(id))
            .and_then(|text| text.parse::<i64>().ok());
        if let Some(interval) = interval {
            let interval = interval.max(0) as u128;
            if interval > max_interval {
                if let Some(next) = least_common_multiple(max_interval, interval) {
                    max_interval = next;
                }
            }
        }
    }
    max_interval
}

fn resolve_dynamic_interval(
    tree: &mut Tree,
    entry: NodeId,
    default_text: &str,
    default_display: ScalarDisplay,
) {
    let current = tree.map_get(entry, "interval");
    let needs_default = match current {
        None => true,
        Some(id) => is_falsy_node(tree, id),
    };
    if needs_default {
        let display = if canonical_integer(default_text).is_some() {
            ScalarDisplay::Number
        } else {
            default_display
        };
        set_map_scalar(tree, entry, "interval", default_text, display);
        return;
    }

    let Some(id) = tree.map_get(entry, "interval") else {
        return;
    };
    let Some(scalar) = tree.scalar(id) else {
        return;
    };
    let (text, display) = (scalar.text.to_string(), scalar.display);
    if display == ScalarDisplay::Number || canonical_integer(&text).is_none() {
        return;
    }
    // Legacy numeric comparison marks canonical integers as numeric for the
    // dumper while preserving non-canonical text such as "04" as quoted.
    let origin = tree.origin(id).cloned();
    let replacement = tree.alloc_scalar(text, ScalarDisplay::Number, origin);
    insert_map_value(tree, entry, "interval", replacement);
}

fn canonical_integer(text: &str) -> Option<i64> {
    let value = text.parse::<i64>().ok()?;
    (value.to_string() == text).then_some(value)
}

fn least_common_multiple(a: u128, b: u128) -> Option<u128> {
    let divisor = greatest_common_divisor(a, b);
    (a / divisor).checked_mul(b)
}

fn greatest_common_divisor(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let remainder = a % b;
        a = b;
        b = remainder;
    }
    a
}

fn resolve_rrd_index(tree: &mut Tree, root: NodeId) {
    let entries = collect_rrd_entries(tree, root);
    let value = if entries.is_empty() {
        let readonly = tree
            .map_get(root, "daemon")
            .and_then(|daemon| tree.map_get(daemon, "readonly"))
            .is_some_and(|readonly| is_truthy_node(tree, readonly));
        if readonly {
            tree.alloc_undef(None)
        } else {
            tree.alloc_array(None)
        }
    } else {
        let array = tree.alloc_array(None);
        for (index, (_, entry)) in entries.iter().enumerate() {
            set_array_value(tree, array, index, *entry);
        }
        array
    };
    insert_map_value(tree, root, "rrd", value);
}

fn collect_rrd_entries(tree: &Tree, root: NodeId) -> Vec<(NodeId, NodeId)> {
    let mut entries = Vec::new();
    for array_key in ["static", "dynamic"] {
        let Some(array) = tree.map_get(root, array_key) else {
            continue;
        };
        if !tree.is_array(array) {
            continue;
        }
        let Some(items) = tree.array_items(array) else {
            continue;
        };
        for entry in items.iter().flatten() {
            if !tree.is_map(*entry) {
                continue;
            }
            let Some(rrd_node) = tree.map_get(*entry, "rrd") else {
                continue;
            };
            if is_truthy_node(tree, rrd_node) {
                entries.push((rrd_node, *entry));
            }
        }
    }
    entries.sort_by_key(|(rrd_node, _)| *rrd_node);
    entries
}

fn resolve_identity(tree: &mut Tree, daemon: NodeId, accounts: &Accounts) {
    let uid = resolve_account_id(tree, daemon, "user", |user| accounts.uid(user));
    let gid = resolve_account_id(tree, daemon, "group", |group| accounts.gid(group));
    set_map_scalar(tree, daemon, "uid", &uid.to_string(), ScalarDisplay::Number);
    set_map_scalar(tree, daemon, "gid", &gid.to_string(), ScalarDisplay::Number);
}

fn resolve_account_id(
    tree: &Tree,
    daemon: NodeId,
    field: &str,
    lookup: impl FnOnce(&str) -> Option<u32>,
) -> u32 {
    tree.map_get(daemon, field)
        .and_then(|id| tree.scalar_text(id))
        .and_then(lookup)
        .unwrap_or(1000)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tree::{NodeShape, ScalarDisplay};
    use tempfile::TempDir;

    trait FixtureExt {
        fn write(&self, name: &str, content: &str) -> PathBuf;
    }

    impl FixtureExt for TempDir {
        fn write(&self, name: &str, content: &str) -> PathBuf {
            let path = self.path().join(name);
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent).expect("create fixture parent directory");
            }
            fs::write(&path, content).expect("write fixture file");
            path
        }
    }

    fn load_one(path: &Path) -> LoadOutcome {
        load_files([path])
    }

    fn array_root(tree: &Tree, key: &str) -> NodeId {
        tree.map_get(tree.root(), key)
            .unwrap_or_else(|| panic!("missing root array '{}'", key))
    }

    fn entry(tree: &Tree, root_key: &str, index: usize) -> NodeId {
        let array = array_root(tree, root_key);
        tree.array_get(array, index)
            .unwrap_or_else(|| panic!("missing {}[{}]", root_key, index))
    }

    fn field_text(tree: &Tree, parent: NodeId, key: &str) -> String {
        let id = tree
            .map_get(parent, key)
            .unwrap_or_else(|| panic!("missing field '{}'", key));
        tree.scalar_text(id)
            .unwrap_or_else(|| panic!("field '{}' is not a scalar", key))
            .to_string()
    }

    fn assert_scalar(
        tree: &Tree,
        id: NodeId,
        text: &str,
        display: ScalarDisplay,
        loc: Option<(&str, usize)>,
    ) {
        let scalar = tree
            .scalar(id)
            .unwrap_or_else(|| panic!("expected scalar, found {:?}", tree.view(id)));
        assert_eq!(scalar.text, text);
        assert_eq!(scalar.display, display);
        match loc {
            Some((file, line)) => {
                assert_eq!(
                    tree.origin(id),
                    Some(&Loc {
                        file: file.to_string(),
                        line
                    })
                );
            }
            None => assert_eq!(tree.origin(id), None),
        }
    }

    #[test]
    fn parses_comments_blank_lines_and_first_equals() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let path = fixture.write(
            "syntax.conf",
            "# comment\n   # indented comment\n\nweb.page.title=Monitor=Status\ndynamic.1.name=load\ndynamic.1.postprocess=$1==0?1:2\ndynamic.1.source=printf a=b\n",
        );
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let file = path.to_string_lossy();
        let web = tree.map_get(tree.root(), "web").unwrap();
        let page = tree.map_get(web, "page").unwrap();
        let title = tree.map_get(page, "title").unwrap();
        assert_scalar(
            tree,
            title,
            "Monitor=Status",
            ScalarDisplay::Text,
            Some((&file, 4)),
        );

        let dynamic = entry(tree, "dynamic", 0);
        let name = tree.map_get(dynamic, "name").unwrap();
        assert_scalar(tree, name, "load", ScalarDisplay::Text, Some((&file, 5)));
        let postprocess = tree.map_get(dynamic, "postprocess").unwrap();
        assert_scalar(
            tree,
            postprocess,
            "$1==0?1:2",
            ScalarDisplay::Text,
            Some((&file, 6)),
        );
        let source = tree.map_get(dynamic, "source").unwrap();
        assert_scalar(
            tree,
            source,
            "printf a=b",
            ScalarDisplay::Text,
            Some((&file, 7)),
        );
    }

    #[test]
    fn groups_dotted_fields_under_one_indexed_entry() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let path = fixture.write(
            "group.conf",
            "dynamic.1.name=load\ndynamic.1.source=/proc/loadavg\ndynamic.1.regexp=(\\S+)\n",
        );
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let dynamic = array_root(tree, "dynamic");
        assert_eq!(tree.array_items(dynamic).unwrap().len(), 1);
        let item = entry(tree, "dynamic", 0);
        assert_eq!(tree.map_keys(item), vec!["name", "source", "regexp"]);
        assert_eq!(field_text(tree, item, "name"), "load");
        assert_eq!(field_text(tree, item, "source"), "/proc/loadavg");
        assert_eq!(field_text(tree, item, "regexp"), "(\\S+)");
    }

    #[test]
    fn preserves_sparse_one_based_indices_and_nested_numeric_paths() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let path = fixture.write(
            "nested.conf",
            "web.status.2.title=Second\nweb.status.1.content.1.1=First detail\nweb.status.1.content.1.2=Second detail\n",
        );
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let web = tree.map_get(tree.root(), "web").unwrap();
        let status = tree.map_get(web, "status").unwrap();
        assert_eq!(tree.array_items(status).unwrap().len(), 2);
        assert!(tree.array_get(status, 0).is_some());
        assert!(tree.array_get(status, 1).is_some());
        assert_eq!(
            field_text(tree, tree.array_get(status, 1).unwrap(), "title"),
            "Second"
        );

        let first_status = tree.array_get(status, 0).unwrap();
        let content = tree.map_get(first_status, "content").unwrap();
        let nested = tree.array_get(content, 0).unwrap();
        assert!(tree.is_array(nested));
        let nested = tree.array_items(nested).unwrap();
        assert_eq!(nested.len(), 2);
        assert_eq!(tree.scalar_text(nested[0].unwrap()), Some("First detail"));
        assert_eq!(tree.scalar_text(nested[1].unwrap()), Some("Second detail"));
    }

    #[test]
    fn remaps_first_appearance_per_root_and_web_content_page() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let path = fixture.write(
            "remap.conf",
            "dynamic.3.name=first\ndynamic.3.source=source1\ndynamic.1.name=second\nstatic.5.name=static_first\nstatic.2.name=static_second\nweb.status.1.content.3.title=content_first\nweb.status.1.content.1.title=content_second\nweb.addons.4.title=addon_first\nweb.addons.2.title=addon_second\n",
        );
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;

        assert_eq!(field_text(tree, entry(tree, "dynamic", 0), "name"), "first");
        assert_eq!(
            field_text(tree, entry(tree, "dynamic", 0), "source"),
            "source1"
        );
        assert_eq!(
            field_text(tree, entry(tree, "dynamic", 1), "name"),
            "second"
        );
        assert_eq!(
            field_text(tree, entry(tree, "static", 0), "name"),
            "static_first"
        );
        assert_eq!(
            field_text(tree, entry(tree, "static", 1), "name"),
            "static_second"
        );

        let web = tree.map_get(tree.root(), "web").unwrap();
        let addons = tree.map_get(web, "addons").unwrap();
        assert_eq!(
            field_text(tree, tree.array_get(addons, 0).unwrap(), "title"),
            "addon_first"
        );
        assert_eq!(
            field_text(tree, tree.array_get(addons, 1).unwrap(), "title"),
            "addon_second"
        );

        let status = tree.map_get(web, "status").unwrap();
        let status_entry = tree.array_get(status, 0).unwrap();
        let content = tree.map_get(status_entry, "content").unwrap();
        assert_eq!(
            field_text(tree, tree.array_get(content, 0).unwrap(), "title"),
            "content_first"
        );
        assert_eq!(
            field_text(tree, tree.array_get(content, 1).unwrap(), "title"),
            "content_second"
        );

        let counter = tree.map_get(tree.root(), "counter").unwrap();
        let page0 = tree.array_get(counter, 0).unwrap();
        assert_eq!(field_text(tree, page0, "dynamic"), "2");
        assert_eq!(field_text(tree, page0, "static"), "2");
        assert_eq!(field_text(tree, page0, "addons"), "2");
        let page1 = tree.array_get(counter, 1).unwrap();
        assert_eq!(field_text(tree, page1, "status"), "2");
        let counter_scalar = tree.map_get(page0, "dynamic").unwrap();
        assert_eq!(
            tree.scalar(counter_scalar).unwrap().display,
            ScalarDisplay::Number
        );
    }

    #[test]
    fn first_appearance_counters_continue_across_files() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let first = fixture.write(
            "first.conf",
            "dynamic.1.name=first\ndynamic.2.name=second\n",
        );
        let second = fixture.write(
            "second.conf",
            "dynamic.1.name=third\nweb.status.1.content.1.title=A\n",
        );
        let outcome = load_files([&first, &second]);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let dynamic = tree.map_get(tree.root(), "dynamic").unwrap();
        assert_eq!(tree.array_items(dynamic).unwrap().len(), 3);
        assert_eq!(field_text(tree, entry(tree, "dynamic", 0), "name"), "first");
        assert_eq!(
            field_text(tree, entry(tree, "dynamic", 1), "name"),
            "second"
        );
        assert_eq!(field_text(tree, entry(tree, "dynamic", 2), "name"), "third");

        let counter = tree.map_get(tree.root(), "counter").unwrap();
        let page0 = tree.array_get(counter, 0).unwrap();
        assert_eq!(field_text(tree, page0, "dynamic"), "3");
        let web = tree.map_get(tree.root(), "web").unwrap();
        let status = tree.map_get(web, "status").unwrap();
        let item = tree.array_get(status, 0).unwrap();
        let content = tree.map_get(item, "content").unwrap();
        assert_eq!(
            field_text(tree, tree.array_get(content, 0).unwrap(), "title"),
            "A"
        );
    }

    #[test]
    fn includes_load_after_the_current_file_in_queue_order() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let grandchild = fixture.write("grandchild.conf", "dynamic.1.name=grandchild\n");
        let child = fixture.write(
            "child.conf",
            &format!("dynamic.1.name=child\ninclude={}\n", grandchild.display()),
        );
        let second_initial = fixture.write("second.conf", "dynamic.1.name=second_initial\n");
        let main = fixture.write(
            "main.conf",
            &format!("include={}\ndynamic.1.name=main\n", child.display()),
        );

        let outcome = load_files([&main, &second_initial]);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let names: Vec<String> = (0..4)
            .map(|index| field_text(tree, entry(tree, "dynamic", index), "name"))
            .collect();
        assert_eq!(names, vec!["main", "second_initial", "child", "grandchild"]);
        assert!(tree.map_get(tree.root(), "include").is_none());
    }

    #[test]
    fn missing_include_is_localized_and_stops_loading() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let path = fixture.write(
            "main.conf",
            "dynamic.1.name=before\ninclude=does-not-exist.conf\ndynamic.1.source=after\n",
        );
        let outcome = load_one(&path);
        assert_eq!(outcome.events.len(), 1);
        let event = &outcome.events[0];
        assert_eq!(event.kind, LoadEventKind::MissingInclude);
        assert_eq!(
            event.loc,
            Some(Loc {
                file: path.to_string_lossy().into_owned(),
                line: 2,
            })
        );
        assert!(event.message.contains("does-not-exist.conf"));
        let tree = &outcome.tree;
        let dynamic = entry(tree, "dynamic", 0);
        assert_eq!(field_text(tree, dynamic, "name"), "before");
        assert!(tree.map_get(dynamic, "source").is_none());
        assert!(tree.map_get(tree.root(), "include").is_none());
    }

    #[test]
    fn include_target_that_is_not_a_regular_file_is_reported() {
        let fixture = TempDir::new().expect("create test fixture directory");
        fs::create_dir(fixture.path().join("folder")).expect("create included directory");
        let folder = fixture.path().join("folder");
        let path = fixture.write("main.conf", &format!("include={}\n", folder.display()));
        let outcome = load_one(&path);
        assert_eq!(outcome.events.len(), 1);
        let event = &outcome.events[0];
        assert_eq!(event.kind, LoadEventKind::InvalidIncludeTarget);
        assert_eq!(
            event.loc,
            Some(Loc {
                file: path.to_string_lossy().into_owned(),
                line: 1,
            })
        );
        assert!(event.message.contains("not a regular file"));
        assert!(outcome
            .tree
            .map_entries(outcome.tree.root())
            .unwrap()
            .is_empty());
    }

    #[test]
    fn include_cycle_is_reported_at_the_offending_include_line() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let a = fixture.path().join("a.conf");
        let b = fixture.path().join("b.conf");
        fixture.write(
            "a.conf",
            &format!("include={}\ndynamic.1.name=a\n", b.display()),
        );
        fixture.write(
            "b.conf",
            &format!("# cycle\ninclude={}\ndynamic.1.name=b\n", a.display()),
        );

        let outcome = load_one(&a);
        assert_eq!(outcome.events.len(), 1);
        let event = &outcome.events[0];
        assert_eq!(event.kind, LoadEventKind::IncludeCycle);
        assert_eq!(
            event.loc,
            Some(Loc {
                file: b.to_string_lossy().into_owned(),
                line: 2,
            })
        );
        assert!(event.message.contains("include cycle"));
        assert_eq!(
            field_text(&outcome.tree, entry(&outcome.tree, "dynamic", 0), "name"),
            "a"
        );
        assert_eq!(
            outcome
                .tree
                .array_items(array_root(&outcome.tree, "dynamic"))
                .unwrap()
                .len(),
            1
        );
    }

    #[test]
    fn missing_primary_file_preserves_legacy_open_error_wording() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let missing = fixture.path().join("missing.conf");
        let outcome = load_one(&missing);
        assert_eq!(outcome.events.len(), 1);
        let event = &outcome.events[0];
        assert_eq!(event.kind, LoadEventKind::OpenFailed);
        assert_eq!(event.loc, None);
        let prefix = format!(
            "Error while openning configuration file \"{}\" because ",
            missing.display()
        );
        assert!(
            event.message.starts_with(&prefix),
            "unexpected message: {}",
            event.message
        );
        assert_eq!(outcome.tree, Tree::new());
    }

    #[test]
    fn malformed_lines_and_keys_are_localized() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let cases = [
            (
                "line.conf",
                "dynamic.1.name=ok\nnot a setting\n",
                LoadEventKind::MalformedLine,
                2,
            ),
            ("empty.conf", "=value\n", LoadEventKind::MalformedKey, 1),
            (
                "double-dot.conf",
                "daemon..port=1\n",
                LoadEventKind::MalformedKey,
                1,
            ),
            (
                "leading-dot.conf",
                ".daemon.port=1\n",
                LoadEventKind::MalformedKey,
                1,
            ),
            (
                "trailing-dot.conf",
                "daemon.port.=1\n",
                LoadEventKind::MalformedKey,
                1,
            ),
            (
                "space.conf",
                "daemon. port=1\n",
                LoadEventKind::MalformedKey,
                1,
            ),
            (
                "zero-index.conf",
                "dynamic.0.name=x\n",
                LoadEventKind::MalformedKey,
                1,
            ),
            (
                "overflow-index.conf",
                "dynamic.999999999999999999999999999999.name=x\n",
                LoadEventKind::MalformedKey,
                1,
            ),
        ];

        for (name, content, expected_kind, expected_line) in cases {
            let path = fixture.write(name, content);
            let outcome = load_one(&path);
            assert_eq!(outcome.events.len(), 1, "case {}", name);
            let event = &outcome.events[0];
            assert_eq!(event.kind, expected_kind, "case {}: {:?}", name, event);
            assert_eq!(
                event.loc,
                Some(Loc {
                    file: path.to_string_lossy().into_owned(),
                    line: expected_line,
                }),
                "case {}",
                name
            );
        }
    }

    #[test]
    fn shape_conflicts_report_the_second_line() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let scalar_then_map =
            fixture.write("scalar-map.conf", "daemon.port=1\ndaemon.port.value=2\n");
        let outcome = load_one(&scalar_then_map);
        assert_eq!(outcome.events.len(), 1);
        let event = &outcome.events[0];
        assert_eq!(event.kind, LoadEventKind::ShapeConflict);
        assert_eq!(
            event.loc,
            Some(Loc {
                file: scalar_then_map.to_string_lossy().into_owned(),
                line: 2,
            })
        );
        assert_eq!(
            event.message,
            "conflicting configuration shape for key 'port': expected map but found scalar"
        );

        let array_vs_map = fixture.write(
            "array-map.conf",
            "web.status.1=scalar\nweb.status.1.title=hello\n",
        );
        let outcome = load_one(&array_vs_map);
        assert_eq!(outcome.events.len(), 1);
        let event = &outcome.events[0];
        assert_eq!(event.kind, LoadEventKind::ShapeConflict);
        assert_eq!(
            event.loc,
            Some(Loc {
                file: array_vs_map.to_string_lossy().into_owned(),
                line: 2,
            })
        );
        assert_eq!(
            event.message,
            "conflicting configuration shape for array index 1: expected map but found scalar"
        );

        let nested_index_parent = fixture.write("index-parent.conf", "1.name=load\n");
        let outcome = load_one(&nested_index_parent);
        assert_eq!(outcome.events.len(), 1);
        let event = &outcome.events[0];
        assert_eq!(event.kind, LoadEventKind::ShapeConflict);
        assert_eq!(
            event.loc,
            Some(Loc {
                file: nested_index_parent.to_string_lossy().into_owned(),
                line: 1,
            })
        );
        assert_eq!(
            event.message,
            "conflicting configuration shape for array index 1: expected map but found map"
        );

        let final_index_parent = fixture.write("final-index.conf", "1=value\n");
        let outcome = load_one(&final_index_parent);
        assert_eq!(outcome.events.len(), 1);
        let event = &outcome.events[0];
        assert_eq!(event.kind, LoadEventKind::ShapeConflict);
        assert_eq!(
            event.loc,
            Some(Loc {
                file: final_index_parent.to_string_lossy().into_owned(),
                line: 1,
            })
        );
        assert_eq!(
            event.message,
            "conflicting configuration shape for array index 1: expected array but found map"
        );
        assert_eq!(outcome.tree.node_count(), 1);
    }

    #[test]
    fn falsy_scalars_can_be_replaced_by_expected_containers() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let path = fixture.write(
            "falsy.conf",
            "daemon.delay=0\ndaemon.delay.value=1\ndaemon.port=\ndaemon.port.number=8888\n",
        );
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let daemon = tree.map_get(tree.root(), "daemon").unwrap();
        let delay = tree.map_get(daemon, "delay").unwrap();
        assert_eq!(field_text(tree, delay, "value"), "1");
        let port = tree.map_get(daemon, "port").unwrap();
        assert_eq!(field_text(tree, port, "number"), "8888");
    }

    #[test]
    fn falsy_array_slots_are_replaced_and_matching_containers_keep_origin() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let path = fixture.write(
            "falsy-array.conf",
            "dynamic.1=0\ndynamic.1.name=load\ndynamic.1.source=direct\n",
        );
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let entry = entry(tree, "dynamic", 0);
        assert!(tree.is_map(entry));
        assert_eq!(
            tree.origin(entry),
            Some(&Loc {
                file: path.to_string_lossy().into_owned(),
                line: 2,
            })
        );
        assert_eq!(field_text(tree, entry, "name"), "load");
        assert_eq!(field_text(tree, entry, "source"), "direct");
    }

    #[test]
    fn final_assignments_replace_existing_containers() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let path = fixture.write(
            "replace.conf",
            "web.status.1.content.1.title=A\nweb.status.1.content=hello\nweb.status.1=scalar\n",
        );
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let web = tree.map_get(tree.root(), "web").unwrap();
        let status = tree.map_get(web, "status").unwrap();
        let item = tree.array_get(status, 0).unwrap();
        let scalar = tree.scalar_text(item).unwrap().to_string();
        assert_eq!(scalar, "scalar");
    }

    #[test]
    fn keeps_gaps_for_unmapped_web_page_indices() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let path = fixture.write("sparse.conf", "web.status.3.title=Third\n");
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let web = tree.map_get(tree.root(), "web").unwrap();
        let status = tree.map_get(web, "status").unwrap();
        let items = tree.array_items(status).unwrap();
        assert_eq!(items.len(), 3);
        assert_eq!(items[0], None);
        assert_eq!(items[1], None);
        assert_eq!(
            field_text(tree, tree.array_get(status, 2).unwrap(), "title"),
            "Third"
        );
    }

    #[test]
    fn remaps_web_statistics_content_independently_from_status_pages() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let first = fixture.write(
            "first.conf",
            "web.statistics.2.content.5.title=First\ndynamic.1.name=load\n",
        );
        let second = fixture.write(
            "second.conf",
            "web.statistics.2.content.5.title=Second\nweb.status.1.content.5.title=Status\n",
        );
        let outcome = load_files([&first, &second]);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let web = tree.map_get(tree.root(), "web").unwrap();
        let statistics = tree.map_get(web, "statistics").unwrap();
        let page = tree.array_get(statistics, 1).unwrap();
        let content = tree.map_get(page, "content").unwrap();
        assert_eq!(tree.array_items(content).unwrap().len(), 2);
        assert_eq!(
            field_text(tree, tree.array_get(content, 0).unwrap(), "title"),
            "First"
        );
        assert_eq!(
            field_text(tree, tree.array_get(content, 1).unwrap(), "title"),
            "Second"
        );

        let status = tree.map_get(web, "status").unwrap();
        let status_page = tree.array_get(status, 0).unwrap();
        let status_content = tree.map_get(status_page, "content").unwrap();
        assert_eq!(
            field_text(tree, tree.array_get(status_content, 0).unwrap(), "title"),
            "Status"
        );

        let counter = tree.map_get(tree.root(), "counter").unwrap();
        let statistics_counter = tree.array_get(counter, 2).unwrap();
        assert_eq!(field_text(tree, statistics_counter, "statistics"), "2");
        assert!(tree.array_get(statistics_counter, 1).is_none());
    }

    #[test]
    fn numeric_looking_values_stay_text_scalars() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let path = fixture.write(
            "numbers.conf",
            "dynamic.1.interval=10\ndynamic.1.default=0\n",
        );
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = &outcome.tree;
        let entry = entry(tree, "dynamic", 0);
        for field in ["interval", "default"] {
            let id = tree.map_get(entry, field).unwrap();
            assert_eq!(tree.scalar_display(id), Some(ScalarDisplay::Text));
        }
        assert_eq!(field_text(tree, entry, "default"), "0");
    }

    #[test]
    fn shipped_configuration_templates_load_without_structural_errors() {
        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let source_root = manifest_dir.join("../../src/etc/rpimonitor");
        let fixture = TempDir::new().expect("create test fixture directory");
        let local_root = fixture.path().to_path_buf();

        let mut sources = Vec::new();
        sources.push(PathBuf::from("daemon.conf"));
        for entry in fs::read_dir(source_root.join("template")).expect("read templates") {
            let entry = entry.expect("read template entry");
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) == Some("conf") {
                sources.push(PathBuf::from("template").join(entry.file_name()));
            }
        }
        assert!(!sources.is_empty());

        for relative in &sources {
            let content = fs::read_to_string(source_root.join(relative)).expect("read template");
            let rewritten = content.replace(
                "include=/etc/rpimonitor/",
                &format!("include={}/", local_root.display()),
            );
            fixture.write(relative.to_str().expect("UTF-8 template path"), &rewritten);
        }

        for relative in &sources {
            let path = local_root.join(relative);
            let outcome = load_one(&path);
            assert!(
                outcome.is_ok(),
                "shipped template {} failed to load: {:?}",
                relative.display(),
                outcome.events
            );
        }
    }

    #[test]
    fn whitespace_only_lines_are_treated_as_blank() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let path = fixture.write("whitespace.conf", "   \n\t\ndynamic.1.name=load\n");
        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        assert_eq!(
            field_text(&outcome.tree, entry(&outcome.tree, "dynamic", 0), "name"),
            "load"
        );
    }

    #[test]
    fn empty_files_produce_an_empty_tree() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let path = fixture.write("empty.conf", "");
        let outcome = load_one(&path);
        assert!(outcome.is_ok());
        let tree = &outcome.tree;
        assert!(tree.map_entries(tree.root()).unwrap().is_empty());
    }

    fn resolve_tree(tree: Tree, context: &ResolveContext) -> Tree {
        resolve(tree, context)
    }

    fn map_field(tree: &Tree, parent: NodeId, key: &str) -> NodeId {
        let id = tree
            .map_get(parent, key)
            .unwrap_or_else(|| panic!("missing map '{}'", key));
        assert!(tree.is_map(id), "field '{}' is not a map", key);
        id
    }

    fn row(tree: &Tree, parent: NodeId, key: &str) -> (String, ScalarDisplay) {
        let id = tree
            .map_get(parent, key)
            .unwrap_or_else(|| panic!("missing field '{}'", key));
        let scalar = tree
            .scalar(id)
            .unwrap_or_else(|| panic!("field '{}' is not a scalar", key));
        (scalar.text.to_string(), scalar.display)
    }

    fn put_scalar(
        tree: &mut Tree,
        map: NodeId,
        key: &str,
        text: &str,
        display: ScalarDisplay,
        origin: Option<Loc>,
    ) -> NodeId {
        let value = tree.alloc_scalar(text, display, origin);
        tree.map_insert(map, key, value).unwrap();
        value
    }

    fn put_map(tree: &mut Tree, parent: NodeId, key: &str) -> NodeId {
        let map = tree.alloc_map(None);
        tree.map_insert(parent, key, map).unwrap();
        map
    }

    fn put_array(tree: &mut Tree, parent: NodeId, key: &str) -> NodeId {
        let array = tree.alloc_array(None);
        tree.map_insert(parent, key, array).unwrap();
        array
    }

    fn push_map(tree: &mut Tree, array: NodeId) -> NodeId {
        let map = tree.alloc_map(None);
        let index = tree.array_items(array).unwrap().len();
        tree.array_set(array, index, map).unwrap();
        map
    }

    fn array_texts(tree: &Tree, id: NodeId) -> Vec<String> {
        tree.array_items(id)
            .unwrap()
            .iter()
            .map(|item| {
                tree.scalar_text(item.expect("non-hole menu entry"))
                    .unwrap()
                    .to_string()
            })
            .collect()
    }

    #[test]
    fn legacy_truthiness_matches_perl_semantics() {
        let mut tree = Tree::new();
        let empty = tree.alloc_scalar("", ScalarDisplay::Text, None);
        let zero = tree.alloc_scalar("0", ScalarDisplay::Text, None);
        let leading_zero = tree.alloc_scalar("00", ScalarDisplay::Text, None);
        let value = tree.alloc_scalar("1", ScalarDisplay::Text, None);
        let map = tree.alloc_map(None);
        let array = tree.alloc_array(None);
        let undef = tree.alloc_undef(None);

        assert_eq!(legacy_truthiness(&tree, empty), Some(Truthiness::Falsy));
        assert_eq!(legacy_truthiness(&tree, zero), Some(Truthiness::Falsy));
        assert_eq!(legacy_truthiness(&tree, undef), Some(Truthiness::Falsy));
        assert_eq!(
            legacy_truthiness(&tree, leading_zero),
            Some(Truthiness::Truthy)
        );
        assert_eq!(legacy_truthiness(&tree, value), Some(Truthiness::Truthy));
        assert_eq!(legacy_truthiness(&tree, map), Some(Truthiness::Truthy));
        assert_eq!(legacy_truthiness(&tree, array), Some(Truthiness::Truthy));
        assert_eq!(legacy_truthiness(&tree, tree.node_count()), None);
    }

    #[test]
    fn falsy_and_absent_defaults_preserve_present_invalid_values() {
        let mut tree = Tree::new();
        let root = tree.root();
        put_scalar(
            &mut tree,
            root,
            "version",
            "configured-version",
            ScalarDisplay::Text,
            None,
        );
        let daemon = put_map(&mut tree, root, "daemon");
        let delay_loc = Loc::new("legacy.conf", 12);
        put_scalar(&mut tree, daemon, "user", "", ScalarDisplay::Text, None);
        put_scalar(&mut tree, daemon, "group", "0", ScalarDisplay::Text, None);
        put_scalar(&mut tree, daemon, "addr", "0", ScalarDisplay::Text, None);
        put_scalar(&mut tree, daemon, "port", "0", ScalarDisplay::Text, None);
        put_scalar(&mut tree, daemon, "noserver", "", ScalarDisplay::Text, None);
        put_scalar(
            &mut tree,
            daemon,
            "readonly",
            "00",
            ScalarDisplay::Text,
            None,
        );
        put_scalar(
            &mut tree,
            daemon,
            "delay",
            "abc",
            ScalarDisplay::Text,
            Some(delay_loc.clone()),
        );
        put_scalar(
            &mut tree,
            daemon,
            "defaultinterval",
            "0",
            ScalarDisplay::Text,
            None,
        );
        put_scalar(
            &mut tree,
            daemon,
            "timeout",
            "00",
            ScalarDisplay::Text,
            None,
        );
        put_scalar(&mut tree, daemon, "webroot", "0", ScalarDisplay::Text, None);
        put_scalar(&mut tree, daemon, "logfile", "0", ScalarDisplay::Text, None);
        let undef = tree.alloc_undef(None);
        tree.map_insert(daemon, "sharedmemkey", undef).unwrap();
        put_scalar(&mut tree, daemon, "uid", "77", ScalarDisplay::Number, None);
        let snmp = put_map(&mut tree, root, "snmpagent");
        put_scalar(
            &mut tree,
            snmp,
            "enterpriseoid",
            "0",
            ScalarDisplay::Text,
            None,
        );
        put_scalar(&mut tree, snmp, "rootoid", "", ScalarDisplay::Text, None);
        put_scalar(
            &mut tree,
            snmp,
            "description",
            "custom description",
            ScalarDisplay::Text,
            None,
        );
        put_scalar(&mut tree, snmp, "revision", "0", ScalarDisplay::Text, None);

        let mut accounts = Accounts::new();
        accounts.insert_user("root", 0);
        accounts.insert_group("staff", 50);
        let mut context = ResolveContext::new("resolved-version");
        context.accounts = accounts;
        let tree = resolve_tree(tree, &context);

        assert_eq!(
            field_text(&tree, tree.root(), "version"),
            "resolved-version"
        );
        let daemon = map_field(&tree, tree.root(), "daemon");
        assert_eq!(
            row(&tree, daemon, "user"),
            ("pi".to_string(), ScalarDisplay::Text)
        );
        assert_eq!(
            row(&tree, daemon, "group"),
            ("pi".to_string(), ScalarDisplay::Text)
        );
        assert_eq!(
            row(&tree, daemon, "addr"),
            ("0.0.0.0".to_string(), ScalarDisplay::Text)
        );
        assert_eq!(
            row(&tree, daemon, "port"),
            ("8888".to_string(), ScalarDisplay::Number)
        );
        assert_eq!(
            row(&tree, daemon, "noserver"),
            ("0".to_string(), ScalarDisplay::Number)
        );
        assert_eq!(
            row(&tree, daemon, "readonly"),
            ("00".to_string(), ScalarDisplay::Text)
        );
        assert_eq!(
            row(&tree, daemon, "delay"),
            ("abc".to_string(), ScalarDisplay::Text)
        );
        let delay = tree.map_get(daemon, "delay").unwrap();
        assert_eq!(tree.origin(delay), Some(&delay_loc));
        assert_eq!(
            row(&tree, daemon, "defaultinterval"),
            ("1".to_string(), ScalarDisplay::Number)
        );
        assert_eq!(
            row(&tree, daemon, "timeout"),
            ("00".to_string(), ScalarDisplay::Text)
        );
        assert_eq!(
            row(&tree, daemon, "webroot"),
            ("/usr/share/rpimonitor/web".to_string(), ScalarDisplay::Text)
        );
        assert_eq!(
            row(&tree, daemon, "logfile"),
            ("/dev/null".to_string(), ScalarDisplay::Text)
        );
        assert_eq!(
            row(&tree, daemon, "sharedmemkey"),
            ("20130906".to_string(), ScalarDisplay::Number)
        );
        assert_eq!(
            row(&tree, daemon, "uid"),
            ("1000".to_string(), ScalarDisplay::Number)
        );
        assert_eq!(
            row(&tree, daemon, "gid"),
            ("1000".to_string(), ScalarDisplay::Number)
        );

        let snmp = map_field(&tree, tree.root(), "snmpagent");
        assert_eq!(
            row(&tree, snmp, "enterpriseoid"),
            ("54321".to_string(), ScalarDisplay::Number)
        );
        assert_eq!(
            row(&tree, snmp, "rootoid"),
            (".1.3.6.1.4.1".to_string(), ScalarDisplay::Text)
        );
        assert_eq!(
            row(&tree, snmp, "description"),
            ("custom description".to_string(), ScalarDisplay::Text)
        );
        assert_eq!(
            row(&tree, snmp, "revision"),
            ("201802030000Z".to_string(), ScalarDisplay::Text)
        );
    }

    #[test]
    fn uid_and_gid_use_configured_accounts_and_fall_back_to_1000() {
        let mut tree = Tree::new();
        let root = tree.root();
        let daemon = put_map(&mut tree, root, "daemon");
        put_scalar(&mut tree, daemon, "user", "root", ScalarDisplay::Text, None);
        put_scalar(
            &mut tree,
            daemon,
            "group",
            "staff",
            ScalarDisplay::Text,
            None,
        );
        let mut accounts = Accounts::new();
        accounts.insert_user("root", 0);
        accounts.insert_group("staff", 50);
        let mut context = ResolveContext::new("version");
        context.accounts = accounts;

        let resolved = resolve_tree(tree, &context);
        let daemon = map_field(&resolved, resolved.root(), "daemon");
        assert_eq!(
            row(&resolved, daemon, "uid"),
            ("0".to_string(), ScalarDisplay::Number)
        );
        assert_eq!(
            row(&resolved, daemon, "gid"),
            ("50".to_string(), ScalarDisplay::Number)
        );

        let mut unknown = Tree::new();
        let root = unknown.root();
        let daemon = put_map(&mut unknown, root, "daemon");
        put_scalar(
            &mut unknown,
            daemon,
            "user",
            "nobody-here",
            ScalarDisplay::Text,
            None,
        );
        put_scalar(
            &mut unknown,
            daemon,
            "group",
            "no-group",
            ScalarDisplay::Text,
            None,
        );
        let resolved = resolve_tree(unknown, &ResolveContext::new("version"));
        let daemon = map_field(&resolved, resolved.root(), "daemon");
        assert_eq!(
            row(&resolved, daemon, "uid"),
            ("1000".to_string(), ScalarDisplay::Number)
        );
        assert_eq!(
            row(&resolved, daemon, "gid"),
            ("1000".to_string(), ScalarDisplay::Number)
        );
    }

    #[test]
    fn web_page_defaults_preserve_overrides_and_build_menu_labels_in_page_order() {
        let mut tree = Tree::new();
        let root = tree.root();
        let web = put_map(&mut tree, root, "web");
        let page = put_map(&mut tree, web, "page");
        put_scalar(
            &mut tree,
            page,
            "icon",
            "img/custom.png",
            ScalarDisplay::Text,
            None,
        );
        let menu = put_map(&mut tree, web, "menu");
        let existing_status_menu = put_array(&mut tree, menu, "status");
        let existing = tree.alloc_scalar("Existing", ScalarDisplay::Text, None);
        tree.array_set(existing_status_menu, 0, existing).unwrap();

        let status = put_array(&mut tree, web, "status");
        let first = push_map(&mut tree, status);
        put_scalar(
            &mut tree,
            first,
            "content",
            "body",
            ScalarDisplay::Text,
            None,
        );
        let second = push_map(&mut tree, status);
        put_scalar(
            &mut tree,
            second,
            "title",
            "Overview",
            ScalarDisplay::Text,
            None,
        );
        let third = push_map(&mut tree, status);
        put_scalar(&mut tree, third, "title", "0", ScalarDisplay::Text, None);

        let statistics = put_array(&mut tree, web, "statistics");
        let stats = push_map(&mut tree, statistics);
        put_scalar(&mut tree, stats, "title", "", ScalarDisplay::Text, None);

        let addons = put_array(&mut tree, web, "addons");
        let first_addon = push_map(&mut tree, addons);
        put_scalar(
            &mut tree,
            first_addon,
            "title",
            "Addon A",
            ScalarDisplay::Text,
            None,
        );
        let no_title = push_map(&mut tree, addons);
        put_scalar(
            &mut tree,
            no_title,
            "content",
            "only body",
            ScalarDisplay::Text,
            None,
        );
        let zero_title = push_map(&mut tree, addons);
        put_scalar(
            &mut tree,
            zero_title,
            "title",
            "0",
            ScalarDisplay::Text,
            None,
        );
        let empty_title = push_map(&mut tree, addons);
        put_scalar(
            &mut tree,
            empty_title,
            "title",
            "",
            ScalarDisplay::Text,
            None,
        );

        let resolved = resolve_tree(tree, &ResolveContext::new("version"));
        let root = resolved.root();
        let web = map_field(&resolved, root, "web");
        let page = map_field(&resolved, web, "page");
        assert_eq!(field_text(&resolved, page, "icon"), "img/custom.png");
        assert_eq!(
            field_text(&resolved, page, "menutitle"),
            "'RPi-Monitor  <sub>('+data.hostname+')</sub>'"
        );
        assert_eq!(
            field_text(&resolved, page, "pagetitle"),
            "'RPi-Monitor ('+data.hostname+')'"
        );

        let menu = map_field(&resolved, web, "menu");
        let status_menu = resolved.map_get(menu, "status").unwrap();
        assert_eq!(
            array_texts(&resolved, status_menu),
            vec!["Existing", "Status", "Overview", "Status"]
        );
        let statistics_menu = resolved.map_get(menu, "statistics").unwrap();
        assert_eq!(array_texts(&resolved, statistics_menu), vec!["Statistics"]);
        let addons_menu = resolved.map_get(menu, "addons").unwrap();
        assert_eq!(array_texts(&resolved, addons_menu), vec!["Addon A"]);
    }

    #[test]
    fn dynamic_intervals_default_from_daemon_and_normalize_numeric_display() {
        let mut tree = Tree::new();
        let root = tree.root();
        let daemon = put_map(&mut tree, root, "daemon");
        put_scalar(
            &mut tree,
            daemon,
            "defaultinterval",
            "4",
            ScalarDisplay::Text,
            None,
        );
        let dynamic = put_array(&mut tree, root, "dynamic");
        let names = [
            "missing",
            "zero",
            "empty",
            "explicit",
            "leading_zero",
            "invalid",
            "already_numeric",
            "container",
        ];
        for name in names {
            let entry = push_map(&mut tree, dynamic);
            put_scalar(&mut tree, entry, "name", name, ScalarDisplay::Text, None);
        }
        let entries: Vec<NodeId> = tree
            .array_items(dynamic)
            .unwrap()
            .iter()
            .map(|item| item.unwrap())
            .collect();
        put_scalar(
            &mut tree,
            entries[1],
            "interval",
            "0",
            ScalarDisplay::Text,
            None,
        );
        put_scalar(
            &mut tree,
            entries[2],
            "interval",
            "",
            ScalarDisplay::Text,
            None,
        );
        let explicit_loc = Loc::new("dynamic.conf", 8);
        put_scalar(
            &mut tree,
            entries[3],
            "interval",
            "2",
            ScalarDisplay::Text,
            Some(explicit_loc.clone()),
        );
        put_scalar(
            &mut tree,
            entries[4],
            "interval",
            "04",
            ScalarDisplay::Text,
            None,
        );
        put_scalar(
            &mut tree,
            entries[5],
            "interval",
            "abc",
            ScalarDisplay::Text,
            None,
        );
        put_scalar(
            &mut tree,
            entries[6],
            "interval",
            "2",
            ScalarDisplay::Number,
            None,
        );
        let container_interval = put_array(&mut tree, entries[7], "interval");

        let resolved = resolve_tree(tree, &ResolveContext::new("version"));
        let dynamic = resolved.map_get(resolved.root(), "dynamic").unwrap();
        let entries: Vec<NodeId> = resolved
            .array_items(dynamic)
            .unwrap()
            .iter()
            .map(|item| item.unwrap())
            .collect();

        for index in [0, 1, 2] {
            assert_eq!(
                row(&resolved, entries[index], "interval"),
                ("4".to_string(), ScalarDisplay::Number),
                "entry {index}"
            );
        }
        assert_eq!(
            row(&resolved, entries[3], "interval"),
            ("2".to_string(), ScalarDisplay::Number)
        );
        assert_eq!(
            resolved.origin(resolved.map_get(entries[3], "interval").unwrap()),
            Some(&explicit_loc)
        );
        assert_eq!(
            row(&resolved, entries[4], "interval"),
            ("04".to_string(), ScalarDisplay::Text)
        );
        assert_eq!(
            row(&resolved, entries[5], "interval"),
            ("abc".to_string(), ScalarDisplay::Text)
        );
        assert_eq!(
            row(&resolved, entries[6], "interval"),
            ("2".to_string(), ScalarDisplay::Number)
        );
        assert_eq!(
            resolved.map_get(entries[7], "interval"),
            Some(container_interval)
        );
        assert_eq!(
            row(&resolved, resolved.root(), "maxinterval"),
            ("4".to_string(), ScalarDisplay::Number)
        );
    }

    #[test]
    fn resolution_reuses_existing_containers_and_creates_missing_ones() {
        let mut tree = Tree::new();
        let root = tree.root();
        let daemon = put_map(&mut tree, root, "daemon");

        let resolved = resolve_tree(tree, &ResolveContext::new("version"));
        let root = resolved.root();
        assert_eq!(resolved.map_get(root, "daemon"), Some(daemon));
        assert_eq!(field_text(&resolved, daemon, "user"), "pi");
        let snmp = resolved
            .map_get(root, "snmpagent")
            .expect("default snmpagent container");
        assert!(resolved.is_map(snmp));
        assert_eq!(resolved.origin(snmp), None);
    }

    #[test]
    fn wrong_kind_containers_are_preserved_without_repair() {
        let mut tree = Tree::new();
        let root = tree.root();
        let daemon = put_map(&mut tree, root, "daemon");
        let port = put_array(&mut tree, daemon, "port");
        let snmpagent = put_scalar(
            &mut tree,
            root,
            "snmpagent",
            "invalid",
            ScalarDisplay::Text,
            None,
        );
        let dynamic = put_scalar(
            &mut tree,
            root,
            "dynamic",
            "invalid",
            ScalarDisplay::Text,
            None,
        );
        let web = put_map(&mut tree, root, "web");
        let page = put_scalar(&mut tree, web, "page", "invalid", ScalarDisplay::Text, None);
        let status = put_scalar(
            &mut tree,
            web,
            "status",
            "invalid",
            ScalarDisplay::Text,
            None,
        );
        let addons = put_scalar(&mut tree, web, "addons", "0", ScalarDisplay::Text, None);

        let resolved = resolve_tree(tree, &ResolveContext::new("version"));
        let root = resolved.root();
        let daemon = map_field(&resolved, root, "daemon");
        assert_eq!(resolved.map_get(root, "snmpagent"), Some(snmpagent));
        assert_eq!(resolved.scalar_text(snmpagent), Some("invalid"));
        assert_eq!(resolved.map_get(root, "dynamic"), Some(dynamic));
        assert_eq!(resolved.scalar_text(dynamic), Some("invalid"));
        assert_eq!(resolved.map_get(daemon, "port"), Some(port));
        assert!(resolved.is_array(port));
        assert_eq!(resolved.map_get(root, "web"), Some(web));
        assert_eq!(resolved.map_get(web, "page"), Some(page));
        assert_eq!(resolved.scalar_text(page), Some("invalid"));
        assert_eq!(resolved.map_get(web, "status"), Some(status));
        assert_eq!(resolved.scalar_text(status), Some("invalid"));
        assert_eq!(resolved.map_get(web, "addons"), Some(addons));
        assert_eq!(resolved.scalar_text(addons), Some("0"));
        assert_eq!(
            row(&resolved, root, "maxinterval"),
            ("1".to_string(), ScalarDisplay::Number)
        );
    }

    #[test]
    fn maxinterval_uses_legacy_lcm_iteration_and_condition() {
        for (intervals, expected) in [
            (&[12, 24, 30][..], "120"),
            (&[2, 3, 4][..], "6"),
            (&[7][..], "7"),
        ] {
            let mut tree = Tree::new();
            let root = tree.root();
            let dynamic = put_array(&mut tree, root, "dynamic");
            for interval in intervals {
                let entry = push_map(&mut tree, dynamic);
                put_scalar(
                    &mut tree,
                    entry,
                    "interval",
                    &interval.to_string(),
                    ScalarDisplay::Text,
                    None,
                );
            }
            let resolved = resolve_tree(tree, &ResolveContext::new("version"));
            assert_eq!(
                row(&resolved, resolved.root(), "maxinterval"),
                (expected.to_string(), ScalarDisplay::Number),
                "intervals {intervals:?}"
            );
        }
    }

    #[test]
    fn sparse_status_entries_still_add_menu_labels_for_holes() {
        let mut tree = Tree::new();
        let root = tree.root();
        let web = put_map(&mut tree, root, "web");
        let status = put_array(&mut tree, web, "status");
        let second = tree.alloc_map(None);
        tree.array_set(status, 1, second).unwrap();
        put_scalar(
            &mut tree,
            second,
            "title",
            "Second",
            ScalarDisplay::Text,
            None,
        );
        let addons = put_array(&mut tree, web, "addons");
        let addon = tree.alloc_map(None);
        tree.array_set(addons, 1, addon).unwrap();
        put_scalar(
            &mut tree,
            addon,
            "title",
            "Addon",
            ScalarDisplay::Text,
            None,
        );

        let resolved = resolve_tree(tree, &ResolveContext::new("version"));
        let web = map_field(&resolved, resolved.root(), "web");
        let menu = map_field(&resolved, web, "menu");
        let status_menu = resolved.map_get(menu, "status").unwrap();
        assert_eq!(
            array_texts(&resolved, status_menu),
            vec!["Status", "Second"]
        );
        let addons_menu = resolved.map_get(menu, "addons").unwrap();
        assert_eq!(array_texts(&resolved, addons_menu), vec!["Addon"]);
    }

    #[test]
    fn rrd_index_shares_entry_identity_in_rrd_declaration_order() {
        let mut tree = Tree::new();
        let root = tree.root();
        let static_entries = put_array(&mut tree, root, "static");
        let dynamic_entries = put_array(&mut tree, root, "dynamic");

        let static_one = push_map(&mut tree, static_entries);
        put_scalar(
            &mut tree,
            static_one,
            "name",
            "static_one",
            ScalarDisplay::Text,
            None,
        );
        put_scalar(
            &mut tree,
            static_one,
            "rrd",
            "GAUGE",
            ScalarDisplay::Text,
            None,
        );

        let dynamic_one = push_map(&mut tree, dynamic_entries);
        put_scalar(
            &mut tree,
            dynamic_one,
            "name",
            "dynamic_one",
            ScalarDisplay::Text,
            None,
        );
        put_scalar(
            &mut tree,
            dynamic_one,
            "rrd",
            "COUNTER",
            ScalarDisplay::Text,
            None,
        );

        let static_empty = push_map(&mut tree, static_entries);
        put_scalar(
            &mut tree,
            static_empty,
            "rrd",
            "",
            ScalarDisplay::Text,
            None,
        );
        let dynamic_zero = push_map(&mut tree, dynamic_entries);
        put_scalar(
            &mut tree,
            dynamic_zero,
            "rrd",
            "0",
            ScalarDisplay::Text,
            None,
        );
        let dynamic_invalid = push_map(&mut tree, dynamic_entries);
        put_scalar(
            &mut tree,
            dynamic_invalid,
            "rrd",
            "NOT_A_TYPE",
            ScalarDisplay::Text,
            None,
        );

        let web = put_map(&mut tree, root, "web");
        let status = put_array(&mut tree, web, "status");
        let status_entry = push_map(&mut tree, status);
        put_scalar(
            &mut tree,
            status_entry,
            "rrd",
            "GAUGE",
            ScalarDisplay::Text,
            None,
        );

        let resolved = resolve_tree(tree, &ResolveContext::new("version"));
        let root = resolved.root();
        let rrd = resolved.map_get(root, "rrd").unwrap();
        assert_eq!(
            resolved.array_items(rrd),
            Some(&[Some(static_one), Some(dynamic_one), Some(dynamic_invalid)][..])
        );
        let static_array = resolved.map_get(root, "static").unwrap();
        let dynamic_array = resolved.map_get(root, "dynamic").unwrap();
        assert_eq!(resolved.array_get(static_array, 0), Some(static_one));
        assert_eq!(resolved.array_get(dynamic_array, 0), Some(dynamic_one));
        assert_eq!(resolved.array_get(dynamic_array, 2), Some(dynamic_invalid));
    }

    #[test]
    fn no_rrd_index_is_undef_in_readonly_mode_and_empty_array_otherwise() {
        let resolved = resolve_tree(Tree::new(), &ResolveContext::new("version"));
        let rrd = resolved
            .map_get(resolved.root(), "rrd")
            .expect("root rrd entry");
        assert!(resolved.is_array(rrd));
        assert_eq!(resolved.array_items(rrd), Some(&[][..]));

        let mut readonly = Tree::new();
        let root = readonly.root();
        let daemon = put_map(&mut readonly, root, "daemon");
        put_scalar(
            &mut readonly,
            daemon,
            "readonly",
            "1",
            ScalarDisplay::Text,
            None,
        );
        let resolved = resolve_tree(readonly, &ResolveContext::new("version"));
        let rrd = resolved
            .map_get(resolved.root(), "rrd")
            .expect("root rrd entry");
        assert_eq!(resolved.shape(rrd), Some(NodeShape::Undef));

        let mut readonly_with_rrd = Tree::new();
        let root = readonly_with_rrd.root();
        let daemon = put_map(&mut readonly_with_rrd, root, "daemon");
        put_scalar(
            &mut readonly_with_rrd,
            daemon,
            "readonly",
            "1",
            ScalarDisplay::Text,
            None,
        );
        let dynamic = put_array(&mut readonly_with_rrd, root, "dynamic");
        let entry = push_map(&mut readonly_with_rrd, dynamic);
        put_scalar(
            &mut readonly_with_rrd,
            entry,
            "rrd",
            "GAUGE",
            ScalarDisplay::Text,
            None,
        );
        let resolved = resolve_tree(readonly_with_rrd, &ResolveContext::new("version"));
        let rrd = resolved
            .map_get(resolved.root(), "rrd")
            .expect("root rrd entry");
        assert_eq!(resolved.array_get(rrd, 0), Some(entry));
    }

    #[test]
    fn addons_without_titles_do_not_create_a_menu() {
        let mut tree = Tree::new();
        let root = tree.root();
        let web = put_map(&mut tree, root, "web");
        let status = put_array(&mut tree, web, "status");
        let page = push_map(&mut tree, status);
        put_scalar(
            &mut tree,
            page,
            "content",
            "Status body",
            ScalarDisplay::Text,
            None,
        );
        let addons = put_array(&mut tree, web, "addons");
        let addon = push_map(&mut tree, addons);
        put_scalar(
            &mut tree,
            addon,
            "content",
            "Addon body",
            ScalarDisplay::Text,
            None,
        );

        let resolved = resolve_tree(tree, &ResolveContext::new("version"));
        let web = map_field(&resolved, resolved.root(), "web");
        let menu = resolved.map_get(web, "menu").unwrap();
        let status_menu = resolved.map_get(menu, "status").unwrap();
        assert_eq!(array_texts(&resolved, status_menu), vec!["Status"]);
        assert!(resolved.map_get(menu, "addons").is_none());
    }

    #[test]
    fn empty_tree_receives_documented_defaults() {
        let tree = resolve_tree(
            Tree::new(),
            &ResolveContext::new("Thu Dec 24 20:58:42 2026"),
        );
        let root = tree.root();

        assert_eq!(
            field_text(&tree, root, "version"),
            "Thu Dec 24 20:58:42 2026"
        );

        let daemon = map_field(&tree, root, "daemon");
        let expected = [
            ("user", "pi", ScalarDisplay::Text),
            ("group", "pi", ScalarDisplay::Text),
            ("addr", "0.0.0.0", ScalarDisplay::Text),
            ("port", "8888", ScalarDisplay::Number),
            ("noserver", "0", ScalarDisplay::Number),
            ("readonly", "0", ScalarDisplay::Number),
            ("delay", "10", ScalarDisplay::Number),
            ("defaultinterval", "1", ScalarDisplay::Number),
            ("timeout", "5", ScalarDisplay::Number),
            ("loglevel", "0", ScalarDisplay::Number),
            ("sharedmemkey", "20130906", ScalarDisplay::Number),
            ("webroot", "/usr/share/rpimonitor/web", ScalarDisplay::Text),
            ("datastore", "/var/lib/rpimonitor", ScalarDisplay::Text),
            ("logfile", "/dev/null", ScalarDisplay::Text),
            ("uid", "1000", ScalarDisplay::Number),
            ("gid", "1000", ScalarDisplay::Number),
        ];
        for (key, text, display) in expected {
            assert_eq!(
                row(&tree, daemon, key),
                (text.to_string(), display),
                "{key}"
            );
        }
        assert_eq!(
            tree.map_keys(daemon),
            vec![
                "user",
                "group",
                "addr",
                "port",
                "noserver",
                "readonly",
                "delay",
                "defaultinterval",
                "timeout",
                "loglevel",
                "sharedmemkey",
                "webroot",
                "datastore",
                "logfile",
                "uid",
                "gid",
            ]
        );

        let snmp = map_field(&tree, root, "snmpagent");
        let expected = [
            ("rootoid", ".1.3.6.1.4.1", ScalarDisplay::Text),
            ("enterpriseoid", "54321", ScalarDisplay::Number),
            ("rpimonitoroid", "42", ScalarDisplay::Number),
            ("mibname", "RPIMONITOR-MIB", ScalarDisplay::Text),
            ("lastupdate", "201802030000Z", ScalarDisplay::Text),
            ("moduleidentity", "rpi-experiences", ScalarDisplay::Text),
            ("organisation", "RPi-Monitor", ScalarDisplay::Text),
            (
                "contactionfo",
                "http://rpi-experiences.blogspot.fr/",
                ScalarDisplay::Text,
            ),
            ("description", "description", ScalarDisplay::Text),
            ("revision", "201802030000Z", ScalarDisplay::Text),
        ];
        for (key, text, display) in expected {
            assert_eq!(row(&tree, snmp, key), (text.to_string(), display), "{key}");
        }

        let web = map_field(&tree, root, "web");
        let page = map_field(&tree, web, "page");
        assert_eq!(field_text(&tree, page, "icon"), "img/logo.png");
        assert_eq!(
            field_text(&tree, page, "menutitle"),
            "'RPi-Monitor  <sub>('+data.hostname+')</sub>'"
        );
        assert_eq!(
            field_text(&tree, page, "pagetitle"),
            "'RPi-Monitor ('+data.hostname+')'"
        );
        for key in ["status", "statistics", "addons"] {
            let id = tree.map_get(web, key).expect("web array");
            assert_eq!(tree.array_items(id), Some(&[][..]), "{key}");
        }
        assert!(tree.map_get(web, "menu").is_none());

        assert_eq!(
            row(&tree, root, "maxinterval"),
            ("1".to_string(), ScalarDisplay::Number)
        );
        let dynamic = tree.map_get(root, "dynamic").expect("dynamic array");
        assert_eq!(tree.array_items(dynamic), Some(&[][..]));

        let rrd = tree.map_get(root, "rrd").expect("rrd index");
        assert!(tree.is_array(rrd));
        assert_eq!(tree.array_items(rrd), Some(&[][..]));
    }

    #[test]
    fn derived_fields_replace_configured_values() {
        let mut tree = Tree::new();
        let root = tree.root();
        let version_loc = Loc::new("legacy.conf", 1);
        put_scalar(
            &mut tree,
            root,
            "version",
            "configured",
            ScalarDisplay::Text,
            Some(version_loc),
        );
        let daemon = put_map(&mut tree, root, "daemon");
        put_scalar(
            &mut tree,
            daemon,
            "user",
            "nobody-here",
            ScalarDisplay::Text,
            None,
        );
        put_scalar(
            &mut tree,
            daemon,
            "port",
            "0",
            ScalarDisplay::Text,
            Some(Loc::new("daemon.conf", 4)),
        );
        put_scalar(&mut tree, daemon, "delay", "abc", ScalarDisplay::Text, None);
        put_scalar(
            &mut tree,
            daemon,
            "uid",
            "77",
            ScalarDisplay::Number,
            Some(Loc::new("daemon.conf", 6)),
        );
        let undef = tree.alloc_undef(None);
        tree.map_insert(daemon, "sharedmemkey", undef).unwrap();
        put_scalar(
            &mut tree,
            daemon,
            "defaultinterval",
            "2",
            ScalarDisplay::Number,
            None,
        );

        let dynamic = put_array(&mut tree, root, "dynamic");
        let first = push_map(&mut tree, dynamic);
        put_scalar(
            &mut tree,
            first,
            "interval",
            "0",
            ScalarDisplay::Text,
            Some(Loc::new("dynamic.conf", 2)),
        );
        let second = push_map(&mut tree, dynamic);
        let second_loc = Loc::new("dynamic.conf", 5);
        put_scalar(
            &mut tree,
            second,
            "interval",
            "4",
            ScalarDisplay::Text,
            Some(second_loc.clone()),
        );
        put_scalar(&mut tree, second, "rrd", "GAUGE", ScalarDisplay::Text, None);
        put_scalar(
            &mut tree,
            root,
            "rrd",
            "old-index",
            ScalarDisplay::Text,
            Some(Loc::new("legacy.conf", 9)),
        );
        put_scalar(
            &mut tree,
            root,
            "maxinterval",
            "99",
            ScalarDisplay::Number,
            Some(Loc::new("legacy.conf", 10)),
        );

        let tree = resolve_tree(tree, &ResolveContext::new("new-version"));
        let root = tree.root();
        assert_eq!(field_text(&tree, root, "version"), "new-version");
        let daemon = map_field(&tree, root, "daemon");
        assert_eq!(
            row(&tree, daemon, "port"),
            ("8888".to_string(), ScalarDisplay::Number)
        );
        assert_eq!(
            row(&tree, daemon, "delay"),
            ("abc".to_string(), ScalarDisplay::Text)
        );
        assert_eq!(
            row(&tree, daemon, "sharedmemkey"),
            ("20130906".to_string(), ScalarDisplay::Number)
        );
        assert_eq!(
            row(&tree, daemon, "uid"),
            ("1000".to_string(), ScalarDisplay::Number)
        );

        let dynamic = tree.map_get(root, "dynamic").unwrap();
        let first = tree.array_get(dynamic, 0).unwrap();
        let second = tree.array_get(dynamic, 1).unwrap();
        assert_eq!(
            row(&tree, first, "interval"),
            ("2".to_string(), ScalarDisplay::Number)
        );
        assert_eq!(
            row(&tree, second, "interval"),
            ("4".to_string(), ScalarDisplay::Number)
        );
        assert_eq!(
            tree.origin(tree.map_get(second, "interval").unwrap()),
            Some(&second_loc)
        );
        assert_eq!(
            row(&tree, root, "maxinterval"),
            ("4".to_string(), ScalarDisplay::Number)
        );
        let rrd = tree.map_get(root, "rrd").unwrap();
        assert_eq!(tree.array_get(rrd, 0), Some(second));
    }

    #[test]
    fn loaded_configuration_is_resolved_by_loader() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let path = fixture.write(
            "config.conf",
            "daemon.port=0\ndaemon.delay=abc\ndynamic.1.interval=0\n",
        );

        let outcome = load_one(&path);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let tree = resolve(outcome.tree, &ResolveContext::new("resolved-version"));

        let root = tree.root();
        assert_eq!(field_text(&tree, root, "version"), "resolved-version");
        let daemon = map_field(&tree, root, "daemon");
        assert_eq!(
            row(&tree, daemon, "port"),
            ("8888".to_string(), ScalarDisplay::Number)
        );
        assert_eq!(
            row(&tree, daemon, "delay"),
            ("abc".to_string(), ScalarDisplay::Text)
        );
        let dynamic = tree.map_get(root, "dynamic").unwrap();
        let entry = tree.array_get(dynamic, 0).unwrap();
        assert_eq!(
            row(&tree, entry, "interval"),
            ("1".to_string(), ScalarDisplay::Number)
        );
    }
}
