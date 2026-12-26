use std::collections::HashMap;
use std::fmt;

use super::tree::{
    ChildSlot, ContainerKind, Loc, NodeId, NodeShape, NodeView, ScalarDisplay, Tree,
};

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

/// Non-I/O inputs required to resolve the effective configuration.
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

/// Owned scalar snapshot recorded in a [`ResolutionReport`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScalarValue {
    pub text: String,
    pub display: ScalarDisplay,
}

/// Dot-separated configuration field path, using one-based array indices as in
/// legacy configuration keys.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FieldPath {
    text: String,
}

impl FieldPath {
    fn field(key: &str) -> Self {
        Self {
            text: key.to_string(),
        }
    }

    fn child(&self, key: &str) -> Self {
        let mut text = self.text.clone();
        if !text.is_empty() {
            text.push('.');
        }
        text.push_str(key);
        Self { text }
    }

    fn index(&self, one_based: usize) -> Self {
        self.child(&one_based.to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.text
    }
}

impl fmt::Display for FieldPath {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.text)
    }
}

/// Reason why resolution recorded a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResolutionKind {
    /// A documented default replaced an absent or legacy-falsy value.
    Default,
    /// A value derived from other settings or runtime inputs.
    Derived,
}

/// Value recorded before or after resolving a field.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ResolutionValue {
    Scalar(ScalarValue),
    Undef,
    /// Container shape only: resolution does not retain a copy of the raw tree.
    Container(NodeShape),
    /// Ordered references to configured entries, used by the root `rrd` index.
    References(Vec<FieldPath>),
}

/// One correction recorded while producing an effective configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolutionEntry {
    pub kind: ResolutionKind,
    pub path: FieldPath,
    /// Value present before resolution; `None` means the field was absent.
    pub previous: Option<ResolutionValue>,
    pub applied: ResolutionValue,
    /// Source location of the previous value when known.
    pub origin: Option<Loc>,
}

/// Ordered record of the documented default values and derived field values
/// applied by [`resolve`].
///
/// Structural containers created to hold defaults are implicit in field paths
/// and are not listed separately; derived menu entries and the `rrd` index are
/// recorded as values.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ResolutionReport {
    entries: Vec<ResolutionEntry>,
}

impl ResolutionReport {
    pub fn entries(&self) -> &[ResolutionEntry] {
        &self.entries
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    fn record(&mut self, entry: ResolutionEntry) {
        self.entries.push(entry);
    }
}

/// Result of resolving a loaded configuration.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EffectiveConfiguration {
    pub tree: Tree,
    pub report: ResolutionReport,
}

/// Apply legacy defaults and derived fields to a merged configuration tree.
///
/// Defaults only replace absent or legacy-falsy scalar values (`""` and `"0"`).
/// Other invalid values are preserved for the strict checker. Account lookups
/// and the version string come from `context`, so this function performs no
/// I/O and produces no output.
pub fn resolve(mut tree: Tree, context: &ResolveContext) -> EffectiveConfiguration {
    let root = tree.root();
    let mut report = ResolutionReport::default();

    record_map_scalar(
        &mut tree,
        root,
        "version",
        FieldPath::field("version"),
        ResolutionKind::Derived,
        ScalarValue {
            text: context.version.clone(),
            display: ScalarDisplay::Text,
        },
        &mut report,
    );

    if let Some(daemon) = ensure_child(&mut tree, root, "daemon", ContainerKind::Map) {
        let daemon_path = FieldPath::field("daemon");
        apply_defaults(
            &mut tree,
            daemon,
            &daemon_path,
            &DAEMON_DEFAULTS,
            &mut report,
        );
        resolve_identity(
            &mut tree,
            daemon,
            &daemon_path,
            &context.accounts,
            &mut report,
        );
    }

    if let Some(snmp) = ensure_child(&mut tree, root, "snmpagent", ContainerKind::Map) {
        apply_defaults(
            &mut tree,
            snmp,
            &FieldPath::field("snmpagent"),
            &SNMP_DEFAULTS,
            &mut report,
        );
    }

    if let Some(web) = ensure_child(&mut tree, root, "web", ContainerKind::Map) {
        if let Some(page) = ensure_child(&mut tree, web, "page", ContainerKind::Map) {
            let page_path = FieldPath::field("web").child("page");
            for (key, value) in PAGE_DEFAULTS {
                apply_scalar_default(
                    &mut tree,
                    page,
                    &page_path,
                    key,
                    value,
                    ScalarDisplay::Text,
                    &mut report,
                );
            }
        }
        let status = ensure_child(&mut tree, web, "status", ContainerKind::Array);
        let statistics = ensure_child(&mut tree, web, "statistics", ContainerKind::Array);
        let addons = ensure_child(&mut tree, web, "addons", ContainerKind::Array);
        build_menu(&mut tree, web, status, statistics, addons, &mut report);
    }

    resolve_dynamics(&mut tree, root, &mut report);
    resolve_rrd_index(&mut tree, root, &mut report);

    EffectiveConfiguration { tree, report }
}

fn insert_scalar(tree: &mut Tree, map: NodeId, key: &str, text: &str, display: ScalarDisplay) {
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

fn snapshot_node(tree: &Tree, id: NodeId) -> Option<ResolutionValue> {
    Some(match tree.view(id)? {
        NodeView::Scalar(scalar) => ResolutionValue::Scalar(ScalarValue {
            text: scalar.text.to_string(),
            display: scalar.display,
        }),
        NodeView::Undef => ResolutionValue::Undef,
        NodeView::Map(_) => ResolutionValue::Container(NodeShape::Map),
        NodeView::Array(_) => ResolutionValue::Container(NodeShape::Array),
    })
}

fn capture_map_field(
    tree: &Tree,
    map: NodeId,
    key: &str,
) -> (Option<ResolutionValue>, Option<Loc>) {
    let Some(id) = tree.map_get(map, key) else {
        return (None, None);
    };
    (snapshot_node(tree, id), tree.origin(id).cloned())
}

fn record_map_scalar(
    tree: &mut Tree,
    map: NodeId,
    key: &str,
    path: FieldPath,
    kind: ResolutionKind,
    value: ScalarValue,
    report: &mut ResolutionReport,
) {
    let (previous, origin) = capture_map_field(tree, map, key);
    insert_scalar(tree, map, key, &value.text, value.display);
    report.record(ResolutionEntry {
        kind,
        path,
        previous,
        applied: ResolutionValue::Scalar(value),
        origin,
    });
}

fn apply_defaults(
    tree: &mut Tree,
    map: NodeId,
    base_path: &FieldPath,
    defaults: &[(&str, &str, ScalarDisplay)],
    report: &mut ResolutionReport,
) {
    for &(key, value, display) in defaults {
        apply_scalar_default(tree, map, base_path, key, value, display, report);
    }
}

fn apply_scalar_default(
    tree: &mut Tree,
    map: NodeId,
    base_path: &FieldPath,
    key: &str,
    value: &str,
    display: ScalarDisplay,
    report: &mut ResolutionReport,
) {
    if let Some(existing) = tree.map_get(map, key) {
        if !is_falsy_node(tree, existing) {
            return;
        }
    }
    record_map_scalar(
        tree,
        map,
        key,
        base_path.child(key),
        ResolutionKind::Default,
        ScalarValue {
            text: value.to_string(),
            display,
        },
        report,
    );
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
    report: &mut ResolutionReport,
) {
    let status_labels = menu_labels(tree, status, Some("Status"));
    let statistics_labels = menu_labels(tree, statistics, Some("Statistics"));
    let addon_labels = menu_labels(tree, addons, None);

    for label in status_labels {
        append_menu_label(tree, web, "status", &label, report);
    }
    for label in statistics_labels {
        append_menu_label(tree, web, "statistics", &label, report);
    }
    for label in addon_labels {
        append_menu_label(tree, web, "addons", &label, report);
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

fn append_menu_label(
    tree: &mut Tree,
    web: NodeId,
    category: &str,
    label: &str,
    report: &mut ResolutionReport,
) {
    let Some(menu) = ensure_child(tree, web, "menu", ContainerKind::Map) else {
        return;
    };
    let Some(array) = ensure_child(tree, menu, category, ContainerKind::Array) else {
        return;
    };
    let index = tree.array_len(array).unwrap_or(0);
    let value = tree.alloc_scalar(label.to_string(), ScalarDisplay::Text, None);
    set_array_value(tree, array, index, value);
    report.record(ResolutionEntry {
        kind: ResolutionKind::Derived,
        path: FieldPath::field("web")
            .child("menu")
            .child(category)
            .index(index + 1),
        previous: None,
        applied: ResolutionValue::Scalar(ScalarValue {
            text: label.to_string(),
            display: ScalarDisplay::Text,
        }),
        origin: None,
    });
}

fn resolve_dynamics(tree: &mut Tree, root: NodeId, report: &mut ResolutionReport) {
    let default_interval = {
        let daemon = tree.map_get(root, "daemon");
        let scalar = daemon
            .and_then(|id| tree.map_get(id, "defaultinterval"))
            .and_then(|id| tree.scalar(id));
        match scalar {
            Some(scalar) => ScalarValue {
                text: scalar.text.to_string(),
                display: scalar.display,
            },
            None => ScalarValue {
                text: "1".to_string(),
                display: ScalarDisplay::Number,
            },
        }
    };

    let max_interval = resolve_dynamic_intervals(tree, root, &default_interval, report);
    record_map_scalar(
        tree,
        root,
        "maxinterval",
        FieldPath::field("maxinterval"),
        ResolutionKind::Derived,
        ScalarValue {
            text: max_interval.to_string(),
            display: ScalarDisplay::Number,
        },
        report,
    );
}

fn resolve_dynamic_intervals(
    tree: &mut Tree,
    root: NodeId,
    default_interval: &ScalarValue,
    report: &mut ResolutionReport,
) -> u128 {
    let mut max_interval: u128 = 1;
    let Some(dynamic) = ensure_child(tree, root, "dynamic", ContainerKind::Array) else {
        return max_interval;
    };
    let len = tree.array_len(dynamic).unwrap_or(0);
    let dynamic_path = FieldPath::field("dynamic");
    for index in 0..len {
        let Some(entry) = tree.array_get(dynamic, index) else {
            continue;
        };
        if !tree.is_map(entry) {
            continue;
        }
        let entry_path = dynamic_path.index(index + 1);
        resolve_dynamic_interval(
            tree,
            entry,
            &entry_path,
            &default_interval.text,
            default_interval.display,
            report,
        );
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
    entry_path: &FieldPath,
    default_text: &str,
    default_display: ScalarDisplay,
    report: &mut ResolutionReport,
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
        record_map_scalar(
            tree,
            entry,
            "interval",
            entry_path.child("interval"),
            ResolutionKind::Default,
            ScalarValue {
                text: default_text.to_string(),
                display,
            },
            report,
        );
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
    let (previous, origin) = capture_map_field(tree, entry, "interval");
    let replacement = tree.alloc_scalar(text.clone(), ScalarDisplay::Number, origin.clone());
    insert_map_value(tree, entry, "interval", replacement);
    report.record(ResolutionEntry {
        kind: ResolutionKind::Derived,
        path: entry_path.child("interval"),
        previous,
        applied: ResolutionValue::Scalar(ScalarValue {
            text,
            display: ScalarDisplay::Number,
        }),
        origin,
    });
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

fn resolve_rrd_index(tree: &mut Tree, root: NodeId, report: &mut ResolutionReport) {
    let entries = collect_rrd_entries(tree, root);
    let (previous, origin) = capture_map_field(tree, root, "rrd");
    let (value, applied) = if entries.is_empty() {
        let readonly = tree
            .map_get(root, "daemon")
            .and_then(|daemon| tree.map_get(daemon, "readonly"))
            .is_some_and(|readonly| is_truthy_node(tree, readonly));
        if readonly {
            (tree.alloc_undef(None), ResolutionValue::Undef)
        } else {
            (
                tree.alloc_array(None),
                ResolutionValue::References(Vec::new()),
            )
        }
    } else {
        let array = tree.alloc_array(None);
        for (index, (_, entry, _)) in entries.iter().enumerate() {
            set_array_value(tree, array, index, *entry);
        }
        let references = entries.into_iter().map(|(_, _, path)| path).collect();
        (array, ResolutionValue::References(references))
    };
    insert_map_value(tree, root, "rrd", value);
    report.record(ResolutionEntry {
        kind: ResolutionKind::Derived,
        path: FieldPath::field("rrd"),
        previous,
        applied,
        origin,
    });
}

fn collect_rrd_entries(tree: &Tree, root: NodeId) -> Vec<(NodeId, NodeId, FieldPath)> {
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
        let base_path = FieldPath::field(array_key);
        for (index, entry) in items.iter().enumerate() {
            let Some(entry) = entry else {
                continue;
            };
            if !tree.is_map(*entry) {
                continue;
            }
            let Some(rrd_node) = tree.map_get(*entry, "rrd") else {
                continue;
            };
            if is_truthy_node(tree, rrd_node) {
                entries.push((rrd_node, *entry, base_path.index(index + 1)));
            }
        }
    }
    entries.sort_by_key(|(rrd_node, _, _)| *rrd_node);
    entries
}

fn is_truthy_node(tree: &Tree, id: NodeId) -> bool {
    matches!(legacy_truthiness(tree, id), Some(Truthiness::Truthy))
}

fn resolve_identity(
    tree: &mut Tree,
    daemon: NodeId,
    daemon_path: &FieldPath,
    accounts: &Accounts,
    report: &mut ResolutionReport,
) {
    let uid = resolve_account_id(tree, daemon, "user", |user| accounts.uid(user));
    let gid = resolve_account_id(tree, daemon, "group", |group| accounts.gid(group));
    record_map_scalar(
        tree,
        daemon,
        "uid",
        daemon_path.child("uid"),
        ResolutionKind::Derived,
        ScalarValue {
            text: uid.to_string(),
            display: ScalarDisplay::Number,
        },
        report,
    );
    record_map_scalar(
        tree,
        daemon,
        "gid",
        daemon_path.child("gid"),
        ResolutionKind::Derived,
        ScalarValue {
            text: gid.to_string(),
            display: ScalarDisplay::Number,
        },
        report,
    );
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
    use crate::config::tree::{Loc, NodeShape};

    fn resolve_tree(tree: Tree, context: &ResolveContext) -> Tree {
        resolve(tree, context).tree
    }

    fn field_text(tree: &Tree, parent: NodeId, key: &str) -> String {
        let id = tree
            .map_get(parent, key)
            .unwrap_or_else(|| panic!("missing field '{}'", key));
        tree.scalar_text(id)
            .unwrap_or_else(|| panic!("field '{}' is not a scalar", key))
            .to_string()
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
    fn falsy_and_absent_defaults_preserve_present_invalid_values_and_provenance() {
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
    fn resolution_report_records_defaults_and_derived_fields_in_order() {
        let effective = resolve(Tree::new(), &ResolveContext::new("resolved-version"));
        assert!(!effective.report.is_empty());
        let entries = effective.report.entries();
        assert_eq!(entries.len(), 32);

        assert_eq!(entries[0].kind, ResolutionKind::Derived);
        assert_eq!(entries[0].path.as_str(), "version");
        assert_eq!(entries[0].path.to_string(), "version");
        assert_eq!(entries[0].previous, None);
        assert_eq!(
            entries[0].applied,
            ResolutionValue::Scalar(ScalarValue {
                text: "resolved-version".to_string(),
                display: ScalarDisplay::Text,
            })
        );
        assert_eq!(entries[0].origin, None);

        let paths: Vec<&str> = entries.iter().map(|entry| entry.path.as_str()).collect();
        assert_eq!(
            paths,
            vec![
                "version",
                "daemon.user",
                "daemon.group",
                "daemon.addr",
                "daemon.port",
                "daemon.noserver",
                "daemon.readonly",
                "daemon.delay",
                "daemon.defaultinterval",
                "daemon.timeout",
                "daemon.loglevel",
                "daemon.sharedmemkey",
                "daemon.webroot",
                "daemon.datastore",
                "daemon.logfile",
                "daemon.uid",
                "daemon.gid",
                "snmpagent.rootoid",
                "snmpagent.enterpriseoid",
                "snmpagent.rpimonitoroid",
                "snmpagent.mibname",
                "snmpagent.lastupdate",
                "snmpagent.moduleidentity",
                "snmpagent.organisation",
                "snmpagent.contactionfo",
                "snmpagent.description",
                "snmpagent.revision",
                "web.page.icon",
                "web.page.menutitle",
                "web.page.pagetitle",
                "maxinterval",
                "rrd",
            ]
        );
        assert!(entries[1..15]
            .iter()
            .all(|entry| entry.kind == ResolutionKind::Default));
        assert_eq!(
            entries[1].applied,
            ResolutionValue::Scalar(ScalarValue {
                text: "pi".to_string(),
                display: ScalarDisplay::Text,
            })
        );
        assert_eq!(entries[15].path.as_str(), "daemon.uid");
        assert_eq!(entries[15].kind, ResolutionKind::Derived);
        assert_eq!(
            entries[15].applied,
            ResolutionValue::Scalar(ScalarValue {
                text: "1000".to_string(),
                display: ScalarDisplay::Number,
            })
        );
        assert!(entries[17..27]
            .iter()
            .all(|entry| entry.kind == ResolutionKind::Default));
        assert!(entries[27..30]
            .iter()
            .all(|entry| entry.kind == ResolutionKind::Default));
        assert_eq!(entries[30].path.as_str(), "maxinterval");
        assert_eq!(entries[30].kind, ResolutionKind::Derived);
        assert_eq!(
            entries[30].applied,
            ResolutionValue::Scalar(ScalarValue {
                text: "1".to_string(),
                display: ScalarDisplay::Number,
            })
        );
        assert_eq!(entries[31].path.as_str(), "rrd");
        assert_eq!(entries[31].kind, ResolutionKind::Derived);
        assert_eq!(entries[31].applied, ResolutionValue::References(Vec::new()));
    }

    #[test]
    fn resolution_report_captures_previous_values_provenance_and_dynamic_corrections() {
        let mut tree = Tree::new();
        let root = tree.root();
        let version_loc = Loc::new("legacy.conf", 1);
        put_scalar(
            &mut tree,
            root,
            "version",
            "configured",
            ScalarDisplay::Text,
            Some(version_loc.clone()),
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
        let port_loc = Loc::new("daemon.conf", 4);
        put_scalar(
            &mut tree,
            daemon,
            "port",
            "0",
            ScalarDisplay::Text,
            Some(port_loc.clone()),
        );
        put_scalar(&mut tree, daemon, "delay", "abc", ScalarDisplay::Text, None);
        let uid_loc = Loc::new("daemon.conf", 6);
        put_scalar(
            &mut tree,
            daemon,
            "uid",
            "77",
            ScalarDisplay::Number,
            Some(uid_loc.clone()),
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
        let first_loc = Loc::new("dynamic.conf", 2);
        put_scalar(
            &mut tree,
            first,
            "interval",
            "0",
            ScalarDisplay::Text,
            Some(first_loc.clone()),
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
        let rrd_prev_loc = Loc::new("legacy.conf", 9);
        put_scalar(
            &mut tree,
            root,
            "rrd",
            "old-index",
            ScalarDisplay::Text,
            Some(rrd_prev_loc.clone()),
        );
        let max_prev_loc = Loc::new("legacy.conf", 10);
        put_scalar(
            &mut tree,
            root,
            "maxinterval",
            "99",
            ScalarDisplay::Number,
            Some(max_prev_loc.clone()),
        );

        let effective = resolve(tree, &ResolveContext::new("new-version"));
        let entries = effective.report.entries();
        let find = |path: &str| {
            entries
                .iter()
                .find(|entry| entry.path.as_str() == path)
                .unwrap_or_else(|| panic!("missing report entry {path}"))
        };

        let version = find("version");
        assert_eq!(version.kind, ResolutionKind::Derived);
        assert_eq!(
            version.previous,
            Some(ResolutionValue::Scalar(ScalarValue {
                text: "configured".to_string(),
                display: ScalarDisplay::Text,
            }))
        );
        assert_eq!(
            version.applied,
            ResolutionValue::Scalar(ScalarValue {
                text: "new-version".to_string(),
                display: ScalarDisplay::Text,
            })
        );
        assert_eq!(version.origin, Some(version_loc));

        let port = find("daemon.port");
        assert_eq!(port.kind, ResolutionKind::Default);
        assert_eq!(
            port.previous,
            Some(ResolutionValue::Scalar(ScalarValue {
                text: "0".to_string(),
                display: ScalarDisplay::Text,
            }))
        );
        assert_eq!(
            port.applied,
            ResolutionValue::Scalar(ScalarValue {
                text: "8888".to_string(),
                display: ScalarDisplay::Number,
            })
        );
        assert_eq!(port.origin, Some(port_loc));

        assert!(entries
            .iter()
            .all(|entry| entry.path.as_str() != "daemon.delay"));
        assert_eq!(
            find("daemon.sharedmemkey").previous,
            Some(ResolutionValue::Undef)
        );

        let uid = find("daemon.uid");
        assert_eq!(uid.kind, ResolutionKind::Derived);
        assert_eq!(
            uid.previous,
            Some(ResolutionValue::Scalar(ScalarValue {
                text: "77".to_string(),
                display: ScalarDisplay::Number,
            }))
        );
        assert_eq!(
            uid.applied,
            ResolutionValue::Scalar(ScalarValue {
                text: "1000".to_string(),
                display: ScalarDisplay::Number,
            })
        );
        assert_eq!(uid.origin, Some(uid_loc));

        let first_interval = find("dynamic.1.interval");
        assert_eq!(first_interval.kind, ResolutionKind::Default);
        assert_eq!(
            first_interval.previous,
            Some(ResolutionValue::Scalar(ScalarValue {
                text: "0".to_string(),
                display: ScalarDisplay::Text,
            }))
        );
        assert_eq!(
            first_interval.applied,
            ResolutionValue::Scalar(ScalarValue {
                text: "2".to_string(),
                display: ScalarDisplay::Number,
            })
        );
        assert_eq!(first_interval.origin, Some(first_loc));

        let second_interval = find("dynamic.2.interval");
        assert_eq!(second_interval.kind, ResolutionKind::Derived);
        assert_eq!(
            second_interval.previous,
            Some(ResolutionValue::Scalar(ScalarValue {
                text: "4".to_string(),
                display: ScalarDisplay::Text,
            }))
        );
        assert_eq!(
            second_interval.applied,
            ResolutionValue::Scalar(ScalarValue {
                text: "4".to_string(),
                display: ScalarDisplay::Number,
            })
        );
        assert_eq!(second_interval.origin, Some(second_loc));

        let maxinterval = find("maxinterval");
        assert_eq!(maxinterval.kind, ResolutionKind::Derived);
        assert_eq!(
            maxinterval.previous,
            Some(ResolutionValue::Scalar(ScalarValue {
                text: "99".to_string(),
                display: ScalarDisplay::Number,
            }))
        );
        assert_eq!(
            maxinterval.applied,
            ResolutionValue::Scalar(ScalarValue {
                text: "4".to_string(),
                display: ScalarDisplay::Number,
            })
        );
        assert_eq!(maxinterval.origin, Some(max_prev_loc));

        let rrd = find("rrd");
        assert_eq!(rrd.kind, ResolutionKind::Derived);
        assert_eq!(
            rrd.previous,
            Some(ResolutionValue::Scalar(ScalarValue {
                text: "old-index".to_string(),
                display: ScalarDisplay::Text,
            }))
        );
        assert_eq!(
            rrd.applied,
            ResolutionValue::References(vec![FieldPath::field("dynamic").index(2)])
        );
        assert_eq!(rrd.origin, Some(rrd_prev_loc));
    }

    #[test]
    fn resolution_report_records_appended_menu_labels_after_existing_entries() {
        let mut tree = Tree::new();
        let root = tree.root();
        let web = put_map(&mut tree, root, "web");
        let menu = put_map(&mut tree, web, "menu");
        let existing_status_menu = put_array(&mut tree, menu, "status");
        let existing = tree.alloc_scalar("Existing", ScalarDisplay::Text, None);
        tree.array_push(existing_status_menu, existing).unwrap();

        let status = put_array(&mut tree, web, "status");
        let first = push_map(&mut tree, status);
        put_scalar(
            &mut tree,
            first,
            "title",
            "Overview",
            ScalarDisplay::Text,
            None,
        );
        let second = push_map(&mut tree, status);
        put_scalar(
            &mut tree,
            second,
            "content",
            "body",
            ScalarDisplay::Text,
            None,
        );

        let statistics = put_array(&mut tree, web, "statistics");
        let stats = push_map(&mut tree, statistics);
        put_scalar(&mut tree, stats, "title", "0", ScalarDisplay::Text, None);

        let addons = put_array(&mut tree, web, "addons");
        let first_addon = push_map(&mut tree, addons);
        put_scalar(
            &mut tree,
            first_addon,
            "title",
            "Addon",
            ScalarDisplay::Text,
            None,
        );
        let second_addon = push_map(&mut tree, addons);
        put_scalar(
            &mut tree,
            second_addon,
            "content",
            "body",
            ScalarDisplay::Text,
            None,
        );

        let effective = resolve(tree, &ResolveContext::new("version"));
        let menu_entries: Vec<&ResolutionEntry> = effective
            .report
            .entries()
            .iter()
            .filter(|entry| entry.path.as_str().starts_with("web.menu."))
            .collect();
        let paths: Vec<&str> = menu_entries
            .iter()
            .map(|entry| entry.path.as_str())
            .collect();
        assert_eq!(
            paths,
            vec![
                "web.menu.status.2",
                "web.menu.status.3",
                "web.menu.statistics.1",
                "web.menu.addons.1",
            ]
        );
        let labels: Vec<String> = menu_entries
            .iter()
            .map(|entry| match &entry.applied {
                ResolutionValue::Scalar(value) => value.text.clone(),
                other => panic!("unexpected menu value: {:?}", other),
            })
            .collect();
        assert_eq!(labels, vec!["Overview", "Status", "Statistics", "Addon"]);
        assert!(menu_entries.iter().all(|entry| {
            entry.kind == ResolutionKind::Derived
                && entry.previous.is_none()
                && entry.origin.is_none()
        }));
    }

    #[test]
    fn resolution_report_records_rrd_undef_and_previous_container_shape() {
        let mut tree = Tree::new();
        let root = tree.root();
        let daemon = put_map(&mut tree, root, "daemon");
        put_scalar(
            &mut tree,
            daemon,
            "readonly",
            "1",
            ScalarDisplay::Text,
            None,
        );
        put_array(&mut tree, root, "rrd");

        let effective = resolve(tree, &ResolveContext::new("version"));
        let rrd = effective
            .report
            .entries()
            .iter()
            .find(|entry| entry.path.as_str() == "rrd")
            .expect("rrd report entry");
        assert_eq!(
            rrd.previous,
            Some(ResolutionValue::Container(NodeShape::Array))
        );
        assert_eq!(rrd.applied, ResolutionValue::Undef);
    }

    #[test]
    fn loaded_configuration_is_consumed_by_resolution_and_reported_with_provenance() {
        use crate::config::loader::load_files;
        use std::fs;
        use std::path::PathBuf;
        use std::sync::atomic::{AtomicUsize, Ordering};

        static NEXT_ID: AtomicUsize = AtomicUsize::new(0);
        let id = NEXT_ID.fetch_add(1, Ordering::Relaxed);
        let dir: PathBuf = std::env::temp_dir().join(format!(
            "rpimonitord-effective-test-{}-{}",
            std::process::id(),
            id
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).expect("create fixture directory");
        let path = dir.join("config.conf");
        fs::write(
            &path,
            "daemon.port=0\ndaemon.delay=abc\ndynamic.1.interval=0\n",
        )
        .expect("write fixture");

        let outcome = load_files([&path]);
        assert!(outcome.is_ok(), "unexpected events: {:?}", outcome.events);
        let effective = resolve(outcome.tree, &ResolveContext::new("resolved-version"));
        let _ = fs::remove_dir_all(&dir);

        let root = effective.tree.root();
        assert_eq!(
            field_text(&effective.tree, root, "version"),
            "resolved-version"
        );
        let daemon = map_field(&effective.tree, root, "daemon");
        assert_eq!(
            row(&effective.tree, daemon, "port"),
            ("8888".to_string(), ScalarDisplay::Number)
        );
        assert_eq!(
            row(&effective.tree, daemon, "delay"),
            ("abc".to_string(), ScalarDisplay::Text)
        );
        let dynamic = effective.tree.map_get(root, "dynamic").unwrap();
        let entry = effective.tree.array_get(dynamic, 0).unwrap();
        assert_eq!(
            row(&effective.tree, entry, "interval"),
            ("1".to_string(), ScalarDisplay::Number)
        );

        let entries = effective.report.entries();
        let port = entries
            .iter()
            .find(|entry| entry.path.as_str() == "daemon.port")
            .expect("port report entry");
        assert_eq!(port.origin, Some(Loc::new(path.to_string_lossy(), 1)));
        assert_eq!(
            port.previous,
            Some(ResolutionValue::Scalar(ScalarValue {
                text: "0".to_string(),
                display: ScalarDisplay::Text,
            }))
        );
        assert!(entries
            .iter()
            .all(|entry| entry.path.as_str() != "daemon.delay"));
        let interval = entries
            .iter()
            .find(|entry| entry.path.as_str() == "dynamic.1.interval")
            .expect("interval report entry");
        assert_eq!(interval.origin, Some(Loc::new(path.to_string_lossy(), 3)));
    }
}
