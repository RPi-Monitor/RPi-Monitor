use std::collections::HashMap;

use super::is_legacy_falsy_text;
use super::tree::{NodeId, NodeKind, ScalarDisplay, Tree};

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

/// Apply legacy defaults and derived fields to a merged configuration tree.
///
/// Defaults only replace absent or legacy-falsy scalar values (`""` and `"0"`).
/// Other invalid values are preserved for the strict checker. Account lookups
/// and the version string come from `context`, so this function performs no
/// I/O and produces no output.
pub fn resolve(mut tree: Tree, context: &ResolveContext) -> Tree {
    let root = tree.root();

    insert_scalar(
        &mut tree,
        root,
        "version",
        &context.version,
        ScalarDisplay::Text,
    );

    if let Some(daemon) = ensure_child(&mut tree, root, "daemon", ChildKind::Map) {
        apply_defaults(&mut tree, daemon, &DAEMON_DEFAULTS);
        resolve_identity(&mut tree, daemon, &context.accounts);
    }

    if let Some(snmp) = ensure_child(&mut tree, root, "snmpagent", ChildKind::Map) {
        apply_defaults(&mut tree, snmp, &SNMP_DEFAULTS);
    }

    if let Some(web) = ensure_child(&mut tree, root, "web", ChildKind::Map) {
        if let Some(page) = ensure_child(&mut tree, web, "page", ChildKind::Map) {
            for (key, value) in PAGE_DEFAULTS {
                apply_scalar_default(&mut tree, page, key, value, ScalarDisplay::Text);
            }
        }
        let status = ensure_child(&mut tree, web, "status", ChildKind::Array);
        let statistics = ensure_child(&mut tree, web, "statistics", ChildKind::Array);
        let addons = ensure_child(&mut tree, web, "addons", ChildKind::Array);
        build_menu(&mut tree, web, status, statistics, addons);
    }

    resolve_dynamics(&mut tree, root);
    resolve_rrd_index(&mut tree, root);

    tree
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
    insert_scalar(tree, map, key, value, display);
}

fn is_falsy_node(tree: &Tree, id: NodeId) -> bool {
    match tree.node(id).map(|node| &node.kind) {
        Some(NodeKind::Undef) => true,
        Some(NodeKind::Scalar(scalar)) => is_legacy_falsy_text(&scalar.text),
        Some(NodeKind::Map(_)) | Some(NodeKind::Array(_)) | None => false,
    }
}

#[derive(Clone, Copy)]
enum ChildKind {
    Map,
    Array,
}

impl ChildKind {
    fn matches(self, tree: &Tree, id: NodeId) -> bool {
        match self {
            Self::Map => tree.is_map(id),
            Self::Array => tree.is_array(id),
        }
    }

    fn alloc(self, tree: &mut Tree) -> NodeId {
        match self {
            Self::Map => tree.alloc_map(None),
            Self::Array => tree.alloc_array(None),
        }
    }
}

fn ensure_child(tree: &mut Tree, parent: NodeId, key: &str, kind: ChildKind) -> Option<NodeId> {
    match tree.map_get(parent, key) {
        Some(id) if kind.matches(tree, id) => Some(id),
        Some(_) => None,
        None => {
            let id = kind.alloc(tree);
            insert_map_value(tree, parent, key, id);
            Some(id)
        }
    }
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
    let len = tree.array_items(array).map_or(0, <[Option<NodeId>]>::len);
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
    let text = tree.scalar_text(id)?;
    (!is_legacy_falsy_text(text)).then(|| text.to_string())
}

fn append_menu_label(tree: &mut Tree, web: NodeId, category: &str, label: &str) {
    let Some(menu) = ensure_child(tree, web, "menu", ChildKind::Map) else {
        return;
    };
    let Some(array) = ensure_child(tree, menu, category, ChildKind::Array) else {
        return;
    };
    let index = tree.array_items(array).map_or(0, <[Option<NodeId>]>::len);
    let value = tree.alloc_scalar(label.to_string(), ScalarDisplay::Text, None);
    set_array_value(tree, array, index, value);
}

fn resolve_dynamics(tree: &mut Tree, root: NodeId) {
    let default_interval = {
        let daemon = tree.map_get(root, "daemon");
        let scalar = daemon
            .and_then(|id| tree.map_get(id, "defaultinterval"))
            .and_then(|id| tree.scalar(id));
        match scalar {
            Some(scalar) => (scalar.text.clone(), scalar.display),
            None => ("1".to_string(), ScalarDisplay::Number),
        }
    };

    let max_interval = resolve_dynamic_intervals(tree, root, &default_interval);
    insert_scalar(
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
    default_interval: &(String, ScalarDisplay),
) -> u128 {
    let mut max_interval: u128 = 1;
    let Some(dynamic) = ensure_child(tree, root, "dynamic", ChildKind::Array) else {
        return max_interval;
    };
    let len = tree.array_items(dynamic).map_or(0, <[Option<NodeId>]>::len);
    for index in 0..len {
        let Some(entry) = tree.array_get(dynamic, index) else {
            continue;
        };
        if !tree.is_map(entry) {
            continue;
        }
        resolve_dynamic_interval(tree, entry, &default_interval.0, default_interval.1);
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
        insert_scalar(tree, entry, "interval", default_text, display);
        return;
    }

    let Some(id) = tree.map_get(entry, "interval") else {
        return;
    };
    let Some(scalar) = tree.scalar(id) else {
        return;
    };
    if scalar.display == ScalarDisplay::Number || canonical_integer(&scalar.text).is_none() {
        return;
    }
    // Legacy numeric comparison marks canonical integers as numeric for the
    // dumper while preserving non-canonical text such as "04" as quoted.
    let text = scalar.text.clone();
    let origin = tree.node(id).and_then(|node| node.origin.clone());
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
    let mut entries = collect_rrd_entries(tree, root);
    entries.sort_by_key(|(rrd_node, _)| *rrd_node);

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
        for (index, (_, entry)) in entries.into_iter().enumerate() {
            set_array_value(tree, array, index, entry);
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

fn is_truthy_node(tree: &Tree, id: NodeId) -> bool {
    match tree.node(id).map(|node| &node.kind) {
        Some(NodeKind::Undef) | None => false,
        Some(NodeKind::Scalar(scalar)) => !is_legacy_falsy_text(&scalar.text),
        Some(NodeKind::Map(_)) | Some(NodeKind::Array(_)) => true,
    }
}

fn resolve_identity(tree: &mut Tree, daemon: NodeId, accounts: &Accounts) {
    let uid = resolve_account_id(tree, daemon, "user", |user| accounts.uid(user));
    let gid = resolve_account_id(tree, daemon, "group", |group| accounts.gid(group));
    insert_scalar(tree, daemon, "uid", &uid.to_string(), ScalarDisplay::Number);
    insert_scalar(tree, daemon, "gid", &gid.to_string(), ScalarDisplay::Number);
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
    use crate::config::tree::{Loc, NodeKind};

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
        (scalar.text.clone(), scalar.display)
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
        let tree = resolve(tree, &context);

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

        let resolved = resolve(tree, &context);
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
        let resolved = resolve(unknown, &ResolveContext::new("version"));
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

        let resolved = resolve(tree, &ResolveContext::new("version"));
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

        let resolved = resolve(tree, &ResolveContext::new("version"));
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

        let resolved = resolve(tree, &ResolveContext::new("version"));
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
            let resolved = resolve(tree, &ResolveContext::new("version"));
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

        let resolved = resolve(tree, &ResolveContext::new("version"));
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

        let resolved = resolve(tree, &ResolveContext::new("version"));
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
        let resolved = resolve(Tree::new(), &ResolveContext::new("version"));
        let rrd = resolved
            .map_get(resolved.root(), "rrd")
            .expect("root rrd entry");
        assert!(matches!(
            resolved.node(rrd).unwrap().kind,
            NodeKind::Array(_)
        ));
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
        let resolved = resolve(readonly, &ResolveContext::new("version"));
        let rrd = resolved
            .map_get(resolved.root(), "rrd")
            .expect("root rrd entry");
        assert_eq!(resolved.node(rrd).unwrap().kind, NodeKind::Undef);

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
        let resolved = resolve(readonly_with_rrd, &ResolveContext::new("version"));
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

        let resolved = resolve(tree, &ResolveContext::new("version"));
        let web = map_field(&resolved, resolved.root(), "web");
        let menu = resolved.map_get(web, "menu").unwrap();
        let status_menu = resolved.map_get(menu, "status").unwrap();
        assert_eq!(array_texts(&resolved, status_menu), vec!["Status"]);
        assert!(resolved.map_get(menu, "addons").is_none());
    }

    #[test]
    fn empty_tree_receives_documented_defaults() {
        let tree = resolve(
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
        assert!(matches!(tree.node(rrd).unwrap().kind, NodeKind::Array(_)));
        assert_eq!(tree.array_items(rrd), Some(&[][..]));
    }
}
