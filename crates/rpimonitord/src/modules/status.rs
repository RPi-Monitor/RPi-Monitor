use crate::config::contribution::{
    apply_scalar_default, ensure_child, legacy_truthiness, set_array_value, ConfigContribution,
    ResolveContext, Truthiness,
};
use crate::config::tree::{ContainerKind, NodeId, ScalarDisplay, Tree};

const PAGE_DEFAULTS: [(&str, &str); 3] = [
    ("icon", "img/logo.png"),
    ("menutitle", "'RPi-Monitor  <sub>('+data.hostname+')</sub>'"),
    ("pagetitle", "'RPi-Monitor ('+data.hostname+')'"),
];

pub struct StatusContribution;

impl ConfigContribution for StatusContribution {
    fn name(&self) -> &'static str {
        "status"
    }

    fn apply_defaults(&self, tree: &mut Tree, _context: &ResolveContext) {
        let root = tree.root();
        let Some(web) = ensure_child(tree, root, "web", ContainerKind::Map) else {
            return;
        };
        if let Some(page) = ensure_child(tree, web, "page", ContainerKind::Map) {
            for (key, value) in PAGE_DEFAULTS {
                apply_scalar_default(tree, page, key, value, ScalarDisplay::Text);
            }
        }
        let status = ensure_child(tree, web, "status", ContainerKind::Array);
        let statistics = ensure_child(tree, web, "statistics", ContainerKind::Array);
        let addons = ensure_child(tree, web, "addons", ContainerKind::Array);
        build_menu(tree, web, status, statistics, addons);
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
