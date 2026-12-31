use std::fs;
use std::path::{Path, PathBuf};

use tempfile::TempDir;

use super::config_registry;
use crate::config::contribution::{
    legacy_truthiness, Accounts, ConfigContribution, ResolveContext, Truthiness,
};
use crate::config::loader::{load_files, LoadOutcome};
use crate::config::tree::{Loc, NodeId, NodeShape, ScalarDisplay, Tree};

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

fn field_text(tree: &Tree, parent: NodeId, key: &str) -> String {
    let id = tree
        .map_get(parent, key)
        .unwrap_or_else(|| panic!("missing field '{}'", key));
    tree.scalar_text(id)
        .unwrap_or_else(|| panic!("field '{}' is not a scalar", key))
        .to_string()
}

fn resolve_tree(tree: Tree, context: &ResolveContext) -> Tree {
    config_registry().resolve(tree, context)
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
    let tree = resolve_tree(outcome.tree, &ResolveContext::new("resolved-version"));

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

#[test]
fn registry_exposes_the_fixed_owner_order() {
    assert_eq!(
        config_registry().names(),
        vec!["core", "daemon", "postprocess", "status", "snmp", "rrd"]
    );
}

#[test]
fn each_contribution_only_touches_its_owned_section() {
    use crate::modules::{
        core::CoreContribution, daemon_config::DaemonConfigContribution,
        postprocess::PostprocessContribution, rrd::RrdContribution, snmp::SnmpContribution,
        status::StatusContribution,
    };

    let context = ResolveContext::new("version");

    let mut core = Tree::new();
    CoreContribution.apply_defaults(&mut core, &context);
    assert_eq!(
        core.map_keys(core.root()),
        vec!["version", "dynamic", "maxinterval"]
    );

    let mut daemon = Tree::new();
    DaemonConfigContribution.apply_defaults(&mut daemon, &context);
    assert_eq!(daemon.map_keys(daemon.root()), vec!["daemon"]);
    assert!(daemon
        .map_keys(daemon.map_get(daemon.root(), "daemon").unwrap())
        .contains(&"uid".to_string()));

    let mut status = Tree::new();
    StatusContribution.apply_defaults(&mut status, &context);
    assert_eq!(status.map_keys(status.root()), vec!["web"]);
    let web = status.map_get(status.root(), "web").unwrap();
    assert_eq!(
        status.map_keys(web),
        vec!["page", "status", "statistics", "addons"]
    );

    let mut snmp = Tree::new();
    SnmpContribution.apply_defaults(&mut snmp, &context);
    assert_eq!(snmp.map_keys(snmp.root()), vec!["snmpagent"]);

    let mut rrd = Tree::new();
    RrdContribution.apply_defaults(&mut rrd, &context);
    assert_eq!(rrd.map_keys(rrd.root()), vec!["rrd"]);

    let mut postprocess = Tree::new();
    let before = postprocess.node_count();
    PostprocessContribution.apply_defaults(&mut postprocess, &context);
    assert!(postprocess
        .map_entries(postprocess.root())
        .unwrap()
        .is_empty());
    assert_eq!(postprocess.node_count(), before);
}

#[test]
fn registry_preserves_wrong_kind_root_sections_without_repair() {
    let mut tree = Tree::new();
    let root = tree.root();
    put_scalar(
        &mut tree,
        root,
        "daemon",
        "invalid",
        ScalarDisplay::Text,
        None,
    );
    put_scalar(&mut tree, root, "web", "invalid", ScalarDisplay::Text, None);
    put_scalar(
        &mut tree,
        root,
        "snmpagent",
        "invalid",
        ScalarDisplay::Text,
        None,
    );

    let resolved = config_registry().resolve(tree, &ResolveContext::new("version"));
    let root = resolved.root();
    for key in ["daemon", "web", "snmpagent"] {
        assert_eq!(field_text(&resolved, root, key), "invalid");
    }
    assert!(resolved.is_array(resolved.map_get(root, "rrd").unwrap()));
}

#[test]
fn dynamic_defaults_skip_holes_and_non_maps_and_preserve_text_defaults() {
    let mut tree = Tree::new();
    let root = tree.root();
    let daemon = put_map(&mut tree, root, "daemon");
    put_scalar(
        &mut tree,
        daemon,
        "defaultinterval",
        "abc",
        ScalarDisplay::Text,
        None,
    );
    let dynamic = put_array(&mut tree, root, "dynamic");
    let scalar_without_rrd = tree.alloc_scalar("hole-skip", ScalarDisplay::Text, None);
    tree.array_set(dynamic, 1, scalar_without_rrd).unwrap();
    // Index 0 stays a hole; index 2 gets a map with no interval so the text
    // daemon default is used.
    let map = tree.alloc_map(None);
    tree.array_set(dynamic, 2, map).unwrap();
    let scalar_entry = tree.alloc_scalar("not-a-map", ScalarDisplay::Text, None);
    tree.array_set(dynamic, 3, scalar_entry).unwrap();
    let negative = push_map(&mut tree, dynamic);
    put_scalar(
        &mut tree,
        negative,
        "interval",
        "-2",
        ScalarDisplay::Text,
        None,
    );

    let resolved = config_registry().resolve(tree, &ResolveContext::new("version"));
    let dynamic = resolved.map_get(resolved.root(), "dynamic").unwrap();
    let first_map = resolved.array_get(dynamic, 2).unwrap();
    assert_eq!(
        row(&resolved, first_map, "interval"),
        ("abc".to_string(), ScalarDisplay::Text)
    );
    let negative = resolved.array_get(dynamic, 4).unwrap();
    assert_eq!(
        row(&resolved, negative, "interval"),
        ("-2".to_string(), ScalarDisplay::Number)
    );
    assert_eq!(
        row(&resolved, resolved.root(), "maxinterval"),
        ("1".to_string(), ScalarDisplay::Number)
    );
}

#[test]
fn rrd_index_skips_non_map_entries_and_handles_non_array_sections() {
    let mut tree = Tree::new();
    let root = tree.root();
    put_scalar(
        &mut tree,
        root,
        "static",
        "not-an-array",
        ScalarDisplay::Text,
        None,
    );
    let dynamic = put_array(&mut tree, root, "dynamic");
    let scalar = tree.alloc_scalar("not-a-map", ScalarDisplay::Text, None);
    tree.array_set(dynamic, 0, scalar).unwrap();
    let entry = push_map(&mut tree, dynamic);
    put_scalar(&mut tree, entry, "rrd", "GAUGE", ScalarDisplay::Text, None);
    let _without_rrd = push_map(&mut tree, dynamic);

    let resolved = config_registry().resolve(tree, &ResolveContext::new("version"));
    let rrd = resolved.map_get(resolved.root(), "rrd").unwrap();
    assert_eq!(resolved.array_get(rrd, 0), Some(entry));
    assert_eq!(resolved.array_len(rrd), Some(1));
}

#[test]
fn status_preserves_incompatible_menu_containers_without_repair() {
    let mut tree = Tree::new();
    let root = tree.root();
    let web = put_map(&mut tree, root, "web");
    let status = put_array(&mut tree, web, "status");
    let page = push_map(&mut tree, status);
    put_scalar(
        &mut tree,
        page,
        "title",
        "Status",
        ScalarDisplay::Text,
        None,
    );
    put_scalar(
        &mut tree,
        web,
        "menu",
        "not-a-map",
        ScalarDisplay::Text,
        None,
    );
    let resolved = config_registry().resolve(tree, &ResolveContext::new("version"));
    let web = resolved.map_get(resolved.root(), "web").unwrap();
    assert_eq!(
        resolved.scalar_text(resolved.map_get(web, "menu").unwrap()),
        Some("not-a-map")
    );

    let mut tree = Tree::new();
    let root = tree.root();
    let web = put_map(&mut tree, root, "web");
    let menu = put_map(&mut tree, web, "menu");
    let bad_status = tree.alloc_map(None);
    tree.map_insert(menu, "status", bad_status).unwrap();
    let status = put_array(&mut tree, web, "status");
    let page = push_map(&mut tree, status);
    put_scalar(
        &mut tree,
        page,
        "title",
        "Status",
        ScalarDisplay::Text,
        None,
    );
    let resolved = config_registry().resolve(tree, &ResolveContext::new("version"));
    let web = resolved.map_get(resolved.root(), "web").unwrap();
    let menu = resolved.map_get(web, "menu").unwrap();
    assert_eq!(resolved.map_get(menu, "status"), Some(bad_status));
}

#[test]
fn maxinterval_lcm_handles_largest_configured_intervals_without_overflow() {
    let mut tree = Tree::new();
    let root = tree.root();
    let dynamic = put_array(&mut tree, root, "dynamic");
    for interval in [9_223_372_036_854_775_806i64, 9_223_372_036_854_775_807] {
        let entry = push_map(&mut tree, dynamic);
        put_scalar(
            &mut tree,
            entry,
            "interval",
            &interval.to_string(),
            ScalarDisplay::Number,
            None,
        );
    }
    let resolved = resolve_tree(tree, &ResolveContext::new("version"));
    assert_eq!(
        row(&resolved, resolved.root(), "maxinterval"),
        (
            "85070591730234615838173535747377725442".to_string(),
            ScalarDisplay::Number,
        )
    );
}
