use crate::config::contribution::ConfigContribution;
use crate::config::diagnostic::{Diagnostic, DiagnosticCode};
use crate::config::loader::{insert_map_value, is_truthy_node, set_array_value, ResolveContext};
use crate::config::tree::{NodeId, Tree};

pub(crate) struct RrdContribution;

impl ConfigContribution for RrdContribution {
    fn apply_defaults(&self, tree: &mut Tree, _context: &ResolveContext) {
        let root = tree.root();
        resolve_rrd_index(tree, root);
    }

    fn validate(&self, tree: &Tree) -> Result<(), Diagnostic> {
        for root_key in ["static", "dynamic"] {
            let Some(array) = tree.map_get(tree.root(), root_key) else {
                continue;
            };
            let Some(items) = tree.array_items(array) else {
                continue;
            };
            for item in items.iter().flatten() {
                if !tree.is_map(*item) {
                    continue;
                }
                validate_entry(tree, *item)?;
            }
        }
        Ok(())
    }
}

fn validate_entry(tree: &Tree, entry: NodeId) -> Result<(), Diagnostic> {
    if let Some(rrd_node) = tree.map_get(entry, "rrd") {
        let Some(rrd) = tree.scalar_text(rrd_node) else {
            return Err(Diagnostic::at_node(
                tree,
                rrd_node,
                DiagnosticCode::InvalidShape,
                "KPI rrd must be a string",
            ));
        };
        if !rrd.is_empty()
            && !matches!(rrd, "GAUGE" | "COUNTER" | "DERIVE" | "ABSOLUTE" | "COMPUTE")
        {
            return Err(Diagnostic::at_node(
                tree,
                rrd_node,
                DiagnosticCode::InvalidRrdType,
                format!(
                    "KPI rrd must be empty or one of GAUGE, COUNTER, DERIVE, ABSOLUTE, COMPUTE (found '{rrd}')"
                ),
            ));
        }
    }

    for field in ["min", "max"] {
        let Some(node) = tree.map_get(entry, field) else {
            continue;
        };
        let Some(text) = tree.scalar_text(node) else {
            return Err(Diagnostic::at_node(
                tree,
                node,
                DiagnosticCode::InvalidShape,
                format!("KPI {field} must be a scalar"),
            ));
        };
        if !is_numeric_bound(text) {
            return Err(Diagnostic::at_node(
                tree,
                node,
                DiagnosticCode::InvalidBound,
                format!("KPI {field} must be numeric or U (found '{text}')"),
            ));
        }
    }
    Ok(())
}

fn is_numeric_bound(text: &str) -> bool {
    text == "U" || text.parse::<f64>().is_ok_and(f64::is_finite)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tree::Loc;
    use crate::config::tree::ScalarDisplay;

    fn tree_with_entries(entries: &[(&str, &[(&str, &str)])]) -> Tree {
        let mut tree = Tree::new();
        let root = tree.root();
        for (root_key, fields) in entries {
            let array = tree.alloc_array(None);
            let entry = tree.alloc_map(None);
            tree.map_insert(root, *root_key, array).unwrap();
            tree.array_set(array, 0, entry).unwrap();
            for (key, value) in *fields {
                let node = tree.alloc_scalar(
                    *value,
                    ScalarDisplay::Text,
                    Some(Loc::new("config.conf", 4)),
                );
                tree.map_insert(entry, *key, node).unwrap();
            }
        }
        tree
    }

    fn assert_invalid(tree: &Tree, code: DiagnosticCode, message_part: &str) {
        let diagnostic = RrdContribution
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
    fn rrd_type_must_be_empty_or_known() {
        for rrd in ["", "GAUGE", "COUNTER", "DERIVE", "ABSOLUTE", "COMPUTE"] {
            let tree = tree_with_entries(&[("static", &[("rrd", rrd)])]);
            assert!(RrdContribution.validate(&tree).is_ok(), "rrd={rrd:?}");
        }
        for rrd in ["gauge", "WRONG", "GAUGE,COUNTER"] {
            let tree = tree_with_entries(&[("dynamic", &[("rrd", rrd)])]);
            assert_invalid(&tree, DiagnosticCode::InvalidRrdType, "rrd");
        }

        let mut tree = Tree::new();
        let root = tree.root();
        let array = tree.alloc_array(None);
        let entry = tree.alloc_map(None);
        let rrd = tree.alloc_map(None);
        tree.map_insert(entry, "rrd", rrd).unwrap();
        tree.map_insert(root, "static", array).unwrap();
        tree.array_set(array, 0, entry).unwrap();
        assert_invalid(&tree, DiagnosticCode::InvalidShape, "rrd");
    }

    #[test]
    fn min_and_max_must_be_numeric_or_u() {
        for bound in ["0", "-1", "1.5", "1e3", "U"] {
            let tree = tree_with_entries(&[("static", &[("min", bound), ("max", bound)])]);
            assert!(RrdContribution.validate(&tree).is_ok(), "bound={bound:?}");
        }
        for bound in ["", "abc", "NaN", "inf", "U1"] {
            let tree = tree_with_entries(&[("dynamic", &[("min", bound)])]);
            assert_invalid(&tree, DiagnosticCode::InvalidBound, "min");
            let tree = tree_with_entries(&[("dynamic", &[("max", bound)])]);
            assert_invalid(&tree, DiagnosticCode::InvalidBound, "max");
        }

        let mut tree = Tree::new();
        let root = tree.root();
        let array = tree.alloc_array(None);
        let entry = tree.alloc_map(None);
        let bound = tree.alloc_map(None);
        tree.map_insert(entry, "max", bound).unwrap();
        tree.map_insert(root, "dynamic", array).unwrap();
        tree.array_set(array, 0, entry).unwrap();
        assert_invalid(&tree, DiagnosticCode::InvalidShape, "max");
    }

    #[test]
    fn entries_are_checked_in_static_then_dynamic_order_and_missing_arrays_are_valid() {
        assert!(RrdContribution.validate(&Tree::new()).is_ok());

        let tree = tree_with_entries(&[
            ("static", &[("rrd", "GAUGE")]),
            ("dynamic", &[("min", "0"), ("max", "100")]),
        ]);
        assert!(RrdContribution.validate(&tree).is_ok());

        let mut sparse = Tree::new();
        let root = sparse.root();
        let array = sparse.alloc_array(None);
        let entry = sparse.alloc_map(None);
        let rrd = sparse.alloc_scalar("GAUGE", ScalarDisplay::Text, None);
        sparse.map_insert(entry, "rrd", rrd).unwrap();
        sparse.map_insert(root, "static", array).unwrap();
        sparse.array_set(array, 2, entry).unwrap();
        assert!(RrdContribution.validate(&sparse).is_ok());
        assert!(RrdContribution
            .validate(&tree_with_entries(&[("static", &[("unknown", "x")])]))
            .is_ok());
    }
}
