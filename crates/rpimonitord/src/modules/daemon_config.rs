use crate::config::contribution::{
    apply_defaults, ensure_child, set_map_scalar, Accounts, ConfigContribution, ResolveContext,
};
use crate::config::tree::{ContainerKind, NodeId, ScalarDisplay, Tree};
use crate::modules::core::DEFAULT_DYNAMIC_INTERVAL;

const DAEMON_DEFAULTS: [(&str, &str, ScalarDisplay); 14] = [
    ("user", "pi", ScalarDisplay::Text),
    ("group", "pi", ScalarDisplay::Text),
    ("addr", "0.0.0.0", ScalarDisplay::Text),
    ("port", "8888", ScalarDisplay::Number),
    ("noserver", "0", ScalarDisplay::Number),
    ("readonly", "0", ScalarDisplay::Number),
    ("delay", "10", ScalarDisplay::Number),
    (
        "defaultinterval",
        DEFAULT_DYNAMIC_INTERVAL,
        ScalarDisplay::Number,
    ),
    ("timeout", "5", ScalarDisplay::Number),
    ("loglevel", "0", ScalarDisplay::Number),
    ("sharedmemkey", "20130906", ScalarDisplay::Number),
    ("webroot", "/usr/share/rpimonitor/web", ScalarDisplay::Text),
    ("datastore", "/var/lib/rpimonitor", ScalarDisplay::Text),
    ("logfile", "/dev/null", ScalarDisplay::Text),
];

pub struct DaemonConfigContribution;

impl ConfigContribution for DaemonConfigContribution {
    fn name(&self) -> &'static str {
        "daemon"
    }

    fn apply_defaults(&self, tree: &mut Tree, context: &ResolveContext) {
        let root = tree.root();
        let Some(daemon) = ensure_child(tree, root, "daemon", ContainerKind::Map) else {
            return;
        };
        apply_defaults(tree, daemon, &DAEMON_DEFAULTS);
        resolve_identity(tree, daemon, &context.accounts);
    }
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
