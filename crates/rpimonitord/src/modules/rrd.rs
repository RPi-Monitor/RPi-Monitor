use crate::config::contribution::{
    insert_map_value, is_truthy_node, set_array_value, ConfigContribution, ResolveContext,
};
use crate::config::tree::{NodeId, Tree};

pub struct RrdContribution;

impl ConfigContribution for RrdContribution {
    fn name(&self) -> &'static str {
        "rrd"
    }

    fn apply_defaults(&self, tree: &mut Tree, _context: &ResolveContext) {
        let root = tree.root();
        resolve_rrd_index(tree, root);
    }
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
