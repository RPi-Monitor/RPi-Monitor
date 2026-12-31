use crate::config::contribution::{
    ensure_child, insert_map_value, is_falsy_node, is_legacy_falsy_text, set_map_scalar,
    ConfigContribution, ResolveContext,
};
use crate::config::tree::{ContainerKind, NodeId, ScalarDisplay, Tree};

/// Default interval used when `daemon.defaultinterval` is absent or falsy.
pub(crate) const DEFAULT_DYNAMIC_INTERVAL: &str = "1";

pub struct CoreContribution;

impl ConfigContribution for CoreContribution {
    fn name(&self) -> &'static str {
        "core"
    }

    fn apply_defaults(&self, tree: &mut Tree, context: &ResolveContext) {
        let root = tree.root();
        set_map_scalar(tree, root, "version", &context.version, ScalarDisplay::Text);
        resolve_dynamics(tree, root);
    }
}

fn resolve_dynamics(tree: &mut Tree, root: NodeId) {
    let (default_text, default_display) = {
        let daemon = tree.map_get(root, "daemon");
        let scalar = daemon
            .and_then(|id| tree.map_get(id, "defaultinterval"))
            .and_then(|id| tree.scalar(id));
        match scalar {
            Some(scalar) if !is_legacy_falsy_text(scalar.text) => {
                (scalar.text.to_string(), scalar.display)
            }
            _ => (DEFAULT_DYNAMIC_INTERVAL.to_string(), ScalarDisplay::Number),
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
                // At this point max_interval < interval <= i64::MAX, so the
                // lcm product is below (i64::MAX)^2 and fits in u128.
                max_interval = least_common_multiple(max_interval, interval);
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
    let Some(id) = tree.map_get(entry, "interval") else {
        set_dynamic_interval_default(tree, entry, default_text, default_display);
        return;
    };
    if is_falsy_node(tree, id) {
        set_dynamic_interval_default(tree, entry, default_text, default_display);
        return;
    }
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

fn set_dynamic_interval_default(
    tree: &mut Tree,
    entry: NodeId,
    default_text: &str,
    default_display: ScalarDisplay,
) {
    let display = if canonical_integer(default_text).is_some() {
        ScalarDisplay::Number
    } else {
        default_display
    };
    set_map_scalar(tree, entry, "interval", default_text, display);
}

fn canonical_integer(text: &str) -> Option<i64> {
    let value = text.parse::<i64>().ok()?;
    (value.to_string() == text).then_some(value)
}

fn least_common_multiple(a: u128, b: u128) -> u128 {
    let divisor = greatest_common_divisor(a, b);
    a / divisor * b
}

fn greatest_common_divisor(mut a: u128, mut b: u128) -> u128 {
    while b != 0 {
        let remainder = a % b;
        a = b;
        b = remainder;
    }
    a
}
