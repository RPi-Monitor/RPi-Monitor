use std::collections::HashSet;

use crate::config::contribution::ConfigContribution;
use crate::config::diagnostic::{Diagnostic, DiagnosticCode};
use crate::config::loader::{
    apply_map_defaults, ensure_child, insert_map_value, is_falsy_node, set_map_scalar, Accounts,
    ResolveContext,
};
use crate::config::tree::{ContainerKind, NodeId, ScalarDisplay, Tree};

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

pub(crate) struct CoreContribution;

impl ConfigContribution for CoreContribution {
    fn apply_defaults(&self, tree: &mut Tree, context: &ResolveContext) {
        let root = tree.root();
        set_map_scalar(tree, root, "version", &context.version, ScalarDisplay::Text);
        if let Some(daemon) = ensure_child(tree, root, "daemon", ContainerKind::Map) {
            apply_map_defaults(tree, daemon, &DAEMON_DEFAULTS);
            resolve_identity(tree, daemon, &context.accounts);
        }
        resolve_dynamics(tree, root);
    }

    fn validate(&self, tree: &Tree) -> Result<(), Diagnostic> {
        validate_daemon(tree)?;
        validate_kpis(tree)
    }
}

fn validate_daemon(tree: &Tree) -> Result<(), Diagnostic> {
    let Some(daemon) = tree.map_get(tree.root(), "daemon") else {
        return Ok(());
    };
    if !tree.is_map(daemon) {
        return Err(Diagnostic::at_node(
            tree,
            daemon,
            DiagnosticCode::InvalidShape,
            "daemon must be a map",
        ));
    }

    validate_integer_field(tree, daemon, "port", 1, 65_535)?;
    validate_integer_field(tree, daemon, "delay", 1, i64::MAX)?;
    validate_integer_field(tree, daemon, "defaultinterval", 1, i64::MAX)?;
    validate_integer_field(tree, daemon, "timeout", 1, i64::MAX)?;
    validate_integer_field(tree, daemon, "noserver", 0, 1)?;
    validate_integer_field(tree, daemon, "readonly", 0, 1)?;
    validate_integer_field(tree, daemon, "loglevel", 0, i64::MAX)?;
    validate_integer_field(tree, daemon, "sharedmemkey", i64::MIN, i64::MAX)?;

    for field in ["user", "group", "addr", "webroot", "datastore", "logfile"] {
        validate_non_empty_string(tree, daemon, "daemon", field)?;
    }
    Ok(())
}

fn validate_integer_field(
    tree: &Tree,
    map: NodeId,
    field: &str,
    min: i64,
    max: i64,
) -> Result<(), Diagnostic> {
    let Some(node) = tree.map_get(map, field) else {
        return Ok(());
    };
    let name = format!("daemon.{field}");
    let value = scalar_integer(tree, node, &name)?;
    if value < min || value > max {
        let message = if max == i64::MAX {
            format!("{name} must be >= {min}")
        } else {
            format!("{name} must be between {min} and {max}")
        };
        return Err(Diagnostic::at_node(
            tree,
            node,
            DiagnosticCode::InvalidRange,
            message,
        ));
    }
    Ok(())
}

fn validate_non_empty_string(
    tree: &Tree,
    map: NodeId,
    section: &str,
    field: &str,
) -> Result<(), Diagnostic> {
    let Some(node) = tree.map_get(map, field) else {
        return Ok(());
    };
    let name = format!("{section}.{field}");
    let Some(text) = tree.scalar_text(node) else {
        return Err(Diagnostic::at_node(
            tree,
            node,
            DiagnosticCode::InvalidShape,
            format!("{name} must be a string"),
        ));
    };
    if text.is_empty() {
        return Err(Diagnostic::at_node(
            tree,
            node,
            DiagnosticCode::EmptyString,
            format!("{name} must not be empty"),
        ));
    }
    Ok(())
}

fn scalar_integer(tree: &Tree, node: NodeId, name: &str) -> Result<i64, Diagnostic> {
    let Some(text) = tree.scalar_text(node) else {
        return Err(Diagnostic::at_node(
            tree,
            node,
            DiagnosticCode::InvalidShape,
            format!("{name} must be a scalar integer"),
        ));
    };
    text.parse::<i64>().map_err(|_| {
        Diagnostic::at_node(
            tree,
            node,
            DiagnosticCode::InvalidInteger,
            format!("{name} must be an integer"),
        )
    })
}

fn validate_kpis(tree: &Tree) -> Result<(), Diagnostic> {
    let mut seen = HashSet::new();
    for root_key in ["static", "dynamic"] {
        let Some(array) = tree.map_get(tree.root(), root_key) else {
            continue;
        };
        if !tree.is_array(array) {
            return Err(Diagnostic::at_node(
                tree,
                array,
                DiagnosticCode::InvalidShape,
                format!("{root_key} must be an array"),
            ));
        }
        let Some(items) = tree.array_items(array) else {
            continue;
        };
        for (index, item) in items.iter().enumerate() {
            let Some(entry) = item else {
                continue;
            };
            let position = index + 1;
            if !tree.is_map(*entry) {
                return Err(Diagnostic::at_node(
                    tree,
                    *entry,
                    DiagnosticCode::InvalidShape,
                    format!("{root_key}.{position} must be an object"),
                ));
            }
            validate_kpi_entry(tree, *entry, root_key, position, &mut seen)?;
        }
    }
    Ok(())
}

fn validate_kpi_entry(
    tree: &Tree,
    entry: NodeId,
    root_key: &str,
    position: usize,
    seen: &mut HashSet<String>,
) -> Result<(), Diagnostic> {
    let name_node = tree.map_get(entry, "name").ok_or_else(|| {
        Diagnostic::at_node(
            tree,
            entry,
            DiagnosticCode::MissingKey,
            format!("{root_key}.{position} is missing required key 'name'"),
        )
    })?;
    let Some(name_text) = tree.scalar_text(name_node) else {
        return Err(Diagnostic::at_node(
            tree,
            name_node,
            DiagnosticCode::InvalidShape,
            format!("{root_key}.{position}.name must be a string"),
        ));
    };
    let names: Vec<&str> = name_text.split(',').collect();
    if names.iter().any(|name| !is_valid_kpi_name(name)) {
        return Err(Diagnostic::at_node(
            tree,
            name_node,
            DiagnosticCode::InvalidName,
            format!(
                "invalid KPI name '{name_text}': expected comma-separated [A-Za-z0-9_]+ values"
            ),
        ));
    }
    for name in names {
        if !seen.insert(name.to_string()) {
            return Err(Diagnostic::at_node(
                tree,
                name_node,
                DiagnosticCode::DuplicateName,
                format!("duplicate KPI name '{name}'"),
            ));
        }
    }

    if let Some(regexp_node) = tree.map_get(entry, "regexp") {
        let Some(regexp) = tree.scalar_text(regexp_node) else {
            return Err(Diagnostic::at_node(
                tree,
                regexp_node,
                DiagnosticCode::InvalidShape,
                format!("{root_key}.{position}.regexp must be a string"),
            ));
        };
        if !regexp.is_empty() {
            if let Err(error) = regex::Regex::new(regexp) {
                return Err(Diagnostic::at_node(
                    tree,
                    regexp_node,
                    DiagnosticCode::InvalidRegex,
                    format!("invalid regexp: {error}"),
                ));
            }
        }
    }

    if root_key == "dynamic" {
        if let Some(interval_node) = tree.map_get(entry, "interval") {
            let name = format!("{root_key}.{position}.interval");
            let interval = scalar_integer(tree, interval_node, &name)?;
            if interval < 1 {
                return Err(Diagnostic::at_node(
                    tree,
                    interval_node,
                    DiagnosticCode::InvalidRange,
                    format!("{name} must be >= 1"),
                ));
            }
        }
    }
    Ok(())
}

fn is_valid_kpi_name(name: &str) -> bool {
    !name.is_empty()
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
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
    // Legacy numeric comparison marks canonical integers as numeric while
    // preserving non-canonical text such as "04" as text.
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
    use crate::config::tree::Loc;
    use crate::config::tree::NodeShape;

    fn put_scalar(
        tree: &mut Tree,
        map: NodeId,
        key: &str,
        text: &str,
        line: Option<usize>,
    ) -> NodeId {
        let origin = line.map(|line| Loc::new("config.conf", line));
        let node = tree.alloc_scalar(text, ScalarDisplay::Text, origin);
        tree.map_insert(map, key, node).unwrap();
        node
    }

    fn daemon_tree(fields: &[(&str, &str)]) -> Tree {
        let mut tree = Tree::new();
        let root = tree.root();
        let daemon = tree.alloc_map(None);
        tree.map_insert(root, "daemon", daemon).unwrap();
        for (key, value) in fields {
            put_scalar(&mut tree, daemon, key, value, Some(1));
        }
        tree
    }

    fn kpi_tree(root_key: &str, fields: &[(&str, &str)]) -> Tree {
        let mut tree = Tree::new();
        let root = tree.root();
        let array = tree.alloc_array(None);
        let entry = tree.alloc_map(Some(Loc::new("config.conf", 2)));
        for (key, value) in fields {
            put_scalar(&mut tree, entry, key, value, Some(3));
        }
        tree.map_insert(root, root_key, array).unwrap();
        tree.array_set(array, 0, entry).unwrap();
        tree
    }

    fn assert_invalid(tree: &Tree, code: DiagnosticCode, message_part: &str) {
        let diagnostic = CoreContribution
            .validate(tree)
            .expect_err("configuration should be rejected");
        assert_eq!(diagnostic.code, code, "message: {}", diagnostic.message);
        assert!(
            diagnostic.message.contains(message_part),
            "message {:?} should contain {:?}",
            diagnostic.message,
            message_part
        );
    }

    #[test]
    fn daemon_integer_settings_are_strictly_validated() {
        let valid = daemon_tree(&[
            ("port", "1"),
            ("delay", "1"),
            ("defaultinterval", "1"),
            ("timeout", "1"),
            ("noserver", "1"),
            ("readonly", "0"),
            ("loglevel", "0"),
            ("sharedmemkey", "-42"),
        ]);
        assert!(CoreContribution.validate(&valid).is_ok());
        let valid_upper = daemon_tree(&[("port", "65535"), ("sharedmemkey", "0")]);
        assert!(CoreContribution.validate(&valid_upper).is_ok());

        let cases = [
            ("port", "0", DiagnosticCode::InvalidRange, "daemon.port"),
            ("port", "65536", DiagnosticCode::InvalidRange, "daemon.port"),
            ("port", "abc", DiagnosticCode::InvalidInteger, "daemon.port"),
            ("delay", "0", DiagnosticCode::InvalidRange, "daemon.delay"),
            ("delay", "-1", DiagnosticCode::InvalidRange, "daemon.delay"),
            (
                "defaultinterval",
                "0",
                DiagnosticCode::InvalidRange,
                "daemon.defaultinterval",
            ),
            (
                "timeout",
                "0",
                DiagnosticCode::InvalidRange,
                "daemon.timeout",
            ),
            (
                "noserver",
                "2",
                DiagnosticCode::InvalidRange,
                "daemon.noserver",
            ),
            (
                "readonly",
                "-1",
                DiagnosticCode::InvalidRange,
                "daemon.readonly",
            ),
            (
                "loglevel",
                "-1",
                DiagnosticCode::InvalidRange,
                "daemon.loglevel",
            ),
            (
                "loglevel",
                "abc",
                DiagnosticCode::InvalidInteger,
                "daemon.loglevel",
            ),
            (
                "sharedmemkey",
                "abc",
                DiagnosticCode::InvalidInteger,
                "daemon.sharedmemkey",
            ),
        ];
        for (key, value, code, message_part) in cases {
            assert_invalid(&daemon_tree(&[(key, value)]), code, message_part);
        }
    }

    #[test]
    fn daemon_strings_must_be_non_empty_and_shapes_must_match() {
        for field in ["user", "group", "addr", "webroot", "datastore", "logfile"] {
            let tree = daemon_tree(&[(field, "")]);
            assert_invalid(
                &tree,
                DiagnosticCode::EmptyString,
                &format!("daemon.{field}"),
            );
            let valid = daemon_tree(&[(field, "value")]);
            assert!(CoreContribution.validate(&valid).is_ok());
        }

        let mut tree = Tree::new();
        let root = tree.root();
        let daemon = tree.alloc_map(None);
        let port = tree.alloc_map(None);
        tree.map_insert(daemon, "port", port).unwrap();
        tree.map_insert(root, "daemon", daemon).unwrap();
        assert_invalid(&tree, DiagnosticCode::InvalidShape, "daemon.port");

        let mut scalar_daemon = Tree::new();
        let root = scalar_daemon.root();
        let daemon = scalar_daemon.alloc_scalar("oops", ScalarDisplay::Text, None);
        scalar_daemon.map_insert(root, "daemon", daemon).unwrap();
        assert_invalid(
            &scalar_daemon,
            DiagnosticCode::InvalidShape,
            "daemon must be a map",
        );

        let unknown = daemon_tree(&[("documented", "x"), ("unknown", "")]);
        assert!(CoreContribution.validate(&unknown).is_ok());
        assert!(CoreContribution.validate(&Tree::new()).is_ok());
    }

    #[test]
    fn kpi_entries_require_objects_names_and_unique_names() {
        let valid = kpi_tree(
            "dynamic",
            &[("name", "cpu_stat,system_stat"), ("interval", "1")],
        );
        assert!(CoreContribution.validate(&valid).is_ok());

        let mut sparse = Tree::new();
        let root = sparse.root();
        let array = sparse.alloc_array(None);
        let entry = sparse.alloc_map(None);
        let name = sparse.alloc_scalar("load", ScalarDisplay::Text, None);
        sparse.map_insert(entry, "name", name).unwrap();
        sparse.map_insert(root, "static", array).unwrap();
        sparse.array_set(array, 2, entry).unwrap();
        assert!(CoreContribution.validate(&sparse).is_ok());

        let mut scalar_root = Tree::new();
        let root = scalar_root.root();
        let static_root = scalar_root.alloc_scalar("x", ScalarDisplay::Text, None);
        scalar_root.map_insert(root, "static", static_root).unwrap();
        assert_invalid(&scalar_root, DiagnosticCode::InvalidShape, "static");

        let mut non_object = Tree::new();
        let root = non_object.root();
        let array = non_object.alloc_array(None);
        let entry = non_object.alloc_scalar("x", ScalarDisplay::Text, None);
        non_object.map_insert(root, "dynamic", array).unwrap();
        non_object.array_set(array, 0, entry).unwrap();
        assert_invalid(&non_object, DiagnosticCode::InvalidShape, "dynamic.1");

        let missing_name = kpi_tree("static", &[("source", "echo 1")]);
        assert_invalid(
            &missing_name,
            DiagnosticCode::MissingKey,
            "missing required key 'name'",
        );

        let mut container_name_tree = Tree::new();
        let root = container_name_tree.root();
        let array = container_name_tree.alloc_array(None);
        let entry = container_name_tree.alloc_map(None);
        let name = container_name_tree.alloc_map(None);
        container_name_tree.map_insert(entry, "name", name).unwrap();
        container_name_tree
            .map_insert(root, "static", array)
            .unwrap();
        container_name_tree.array_set(array, 0, entry).unwrap();
        assert_invalid(
            &container_name_tree,
            DiagnosticCode::InvalidShape,
            "name must be a string",
        );

        for bad_name in ["", "bad-name", "a b", "a,", ",a", "a,,b", "a.b"] {
            let tree = kpi_tree("static", &[("name", bad_name)]);
            assert_invalid(&tree, DiagnosticCode::InvalidName, "invalid KPI name");
        }

        let duplicate_in_entry = kpi_tree("dynamic", &[("name", "load,load")]);
        assert_invalid(
            &duplicate_in_entry,
            DiagnosticCode::DuplicateName,
            "duplicate KPI name 'load'",
        );

        let mut duplicate_across = kpi_tree("static", &[("name", "load")]);
        let root = duplicate_across.root();
        let dynamic = duplicate_across.alloc_array(None);
        let entry = duplicate_across.alloc_map(None);
        let second_name = duplicate_across.alloc_scalar("load", ScalarDisplay::Text, None);
        duplicate_across
            .map_insert(entry, "name", second_name)
            .unwrap();
        duplicate_across
            .map_insert(root, "dynamic", dynamic)
            .unwrap();
        duplicate_across.array_set(dynamic, 0, entry).unwrap();
        let diagnostic = CoreContribution
            .validate(&duplicate_across)
            .expect_err("duplicate across static/dynamic should fail");
        assert_eq!(diagnostic.code, DiagnosticCode::DuplicateName);
        assert!(diagnostic.message.contains("duplicate KPI name 'load'"));
    }

    #[test]
    fn kpi_regexp_must_compile_when_present_and_non_empty() {
        for regexp in ["", r"(\d+)", r"^\s+(.*)\s+\d+"] {
            let tree = kpi_tree("static", &[("name", "metric"), ("regexp", regexp)]);
            assert!(
                CoreContribution.validate(&tree).is_ok(),
                "regexp={regexp:?}"
            );
        }

        let invalid = kpi_tree("static", &[("name", "metric"), ("regexp", "(")]);
        assert_invalid(&invalid, DiagnosticCode::InvalidRegex, "regexp");

        let mut tree = Tree::new();
        let root = tree.root();
        let array = tree.alloc_array(None);
        let entry = tree.alloc_map(None);
        let name = tree.alloc_scalar("metric", ScalarDisplay::Text, None);
        let regexp = tree.alloc_map(None);
        tree.map_insert(entry, "name", name).unwrap();
        tree.map_insert(entry, "regexp", regexp).unwrap();
        tree.map_insert(root, "static", array).unwrap();
        tree.array_set(array, 0, entry).unwrap();
        assert_invalid(&tree, DiagnosticCode::InvalidShape, "regexp");
    }

    #[test]
    fn legacy_tolerance_for_source_regexp_default_and_opaque_fields_is_preserved() {
        let legacy = kpi_tree(
            "static",
            &[
                ("name", "metric"),
                ("source", ""),
                ("regexp", ""),
                ("default", ""),
                ("postprocess", "not validated here"),
                ("data.missing", "kept opaque"),
            ],
        );
        assert!(CoreContribution.validate(&legacy).is_ok());

        let template = kpi_tree("static", &[("name", "metric"), ("default", "42")]);
        assert!(CoreContribution.validate(&template).is_ok());
    }

    #[test]
    fn dynamic_interval_must_be_positive_integer_when_present() {
        let absent = kpi_tree("dynamic", &[("name", "metric")]);
        assert!(CoreContribution.validate(&absent).is_ok());
        let one = kpi_tree("dynamic", &[("name", "metric"), ("interval", "1")]);
        assert!(CoreContribution.validate(&one).is_ok());

        for (value, code) in [
            ("0", DiagnosticCode::InvalidRange),
            ("-2", DiagnosticCode::InvalidRange),
            ("abc", DiagnosticCode::InvalidInteger),
        ] {
            let tree = kpi_tree("dynamic", &[("name", "metric"), ("interval", value)]);
            assert_invalid(&tree, code, "dynamic.1.interval");
        }

        let mut tree = Tree::new();
        let root = tree.root();
        let array = tree.alloc_array(None);
        let entry = tree.alloc_map(None);
        let name = tree.alloc_scalar("metric", ScalarDisplay::Text, None);
        let interval = tree.alloc_map(None);
        tree.map_insert(entry, "name", name).unwrap();
        tree.map_insert(entry, "interval", interval).unwrap();
        tree.map_insert(root, "dynamic", array).unwrap();
        tree.array_set(array, 0, entry).unwrap();
        assert_invalid(&tree, DiagnosticCode::InvalidShape, "interval");
    }

    #[test]
    fn validation_reports_file_or_command_line_locations() {
        let tree = daemon_tree(&[("port", "0")]);
        let diagnostic = CoreContribution.validate(&tree).unwrap_err();
        assert_eq!(
            diagnostic.location,
            Some(crate::config::diagnostic::DiagnosticLocation::File(
                Loc::new("config.conf", 1)
            ))
        );

        let mut tree = Tree::new();
        let root = tree.root();
        let daemon = tree.alloc_map(None);
        let port = tree.alloc_scalar("0", ScalarDisplay::Text, None);
        tree.map_insert(daemon, "port", port).unwrap();
        tree.map_insert(root, "daemon", daemon).unwrap();
        let diagnostic = CoreContribution.validate(&tree).unwrap_err();
        assert_eq!(
            diagnostic.location,
            Some(crate::config::diagnostic::DiagnosticLocation::CommandLine)
        );
        assert_eq!(tree.shape(daemon), Some(NodeShape::Map));
    }
}
