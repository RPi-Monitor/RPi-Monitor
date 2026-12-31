use std::collections::HashMap;
use std::fmt;

use super::tree::{ChildSlot, ContainerKind, Loc, NodeId, NodeView, ScalarDisplay, Tree};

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

/// Severity carried by a configuration diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    /// The configuration is invalid.
    Error,
}

impl fmt::Display for Severity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("error")
    }
}

/// Source location attached to a configuration diagnostic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiagnosticLocation {
    /// A location inside a configuration file.
    File(Loc),
    /// A command-line option or value.
    CommandLine,
}

impl fmt::Display for DiagnosticLocation {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::File(loc) => write!(formatter, "{loc}"),
            Self::CommandLine => formatter.write_str("command line"),
        }
    }
}

/// Structured configuration diagnostic produced by a contribution checker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: &'static str,
    pub message: String,
    pub location: DiagnosticLocation,
}

impl Diagnostic {
    /// Build a diagnostic from its structured fields.
    pub fn new(
        severity: Severity,
        code: &'static str,
        message: impl Into<String>,
        location: DiagnosticLocation,
    ) -> Self {
        Self {
            severity,
            code,
            message: message.into(),
            location,
        }
    }
}

impl fmt::Display for Diagnostic {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            formatter,
            "{}: {}: {}",
            self.location, self.severity, self.message
        )
    }
}

/// A named owner of defaults, derived fields and validation for its configuration.
pub trait ConfigContribution: Send + Sync {
    /// Stable owner name used to inspect registry order.
    fn name(&self) -> &'static str;

    /// Apply this owner's defaults and derived fields without performing I/O.
    fn apply_defaults(&self, tree: &mut Tree, context: &ResolveContext);

    /// Validate this owner's rules, returning the first diagnostic.
    fn validate(&self, _tree: &Tree) -> Result<(), Diagnostic> {
        Ok(())
    }
}

/// Explicit ordered registry of configuration contributions.
pub struct ConfigRegistry {
    contributions: &'static [&'static dyn ConfigContribution],
}

impl ConfigRegistry {
    /// Build a registry over contributions in their fixed application order.
    pub fn new(contributions: &'static [&'static dyn ConfigContribution]) -> Self {
        Self { contributions }
    }

    /// Apply every contribution in order and return the resolved tree.
    pub fn resolve(&self, mut tree: Tree, context: &ResolveContext) -> Tree {
        for contribution in self.contributions {
            contribution.apply_defaults(&mut tree, context);
        }
        tree
    }

    /// Run every contribution checker in order, stopping at the first diagnostic.
    pub fn validate(&self, tree: &Tree) -> Result<(), Diagnostic> {
        for contribution in self.contributions {
            contribution.validate(tree)?;
        }
        Ok(())
    }

    /// Return contribution names in application order.
    pub fn names(&self) -> Vec<&'static str> {
        self.contributions
            .iter()
            .map(|contribution| contribution.name())
            .collect()
    }
}

/// Legacy truthiness: only `undef`, `""` and `"0"` are falsy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Truthiness {
    Falsy,
    Truthy,
}

pub(crate) fn set_map_scalar(
    tree: &mut Tree,
    map: NodeId,
    key: &str,
    text: &str,
    display: ScalarDisplay,
) {
    let value = tree.alloc_scalar(text.to_string(), display, None);
    insert_map_value(tree, map, key, value);
}

pub(crate) fn insert_map_value(tree: &mut Tree, map: NodeId, key: &str, value: NodeId) {
    // Invariant: callers pass the root or nodes checked by `ensure_child`, so
    // every mutation targets a map node that exists in the same tree.
    let result = tree.map_insert(map, key, value);
    debug_assert!(
        result.is_ok(),
        "resolved configuration map {map} must accept key '{key}'"
    );
}

pub(crate) fn set_array_value(tree: &mut Tree, array: NodeId, index: usize, value: NodeId) {
    // Invariant: callers pass arrays obtained from the same tree.
    let result = tree.array_set(array, index, value);
    debug_assert!(
        result.is_ok(),
        "resolved configuration array {array} must accept index {index}"
    );
}

pub(crate) fn apply_defaults(
    tree: &mut Tree,
    map: NodeId,
    defaults: &[(&str, &str, ScalarDisplay)],
) {
    for &(key, value, display) in defaults {
        apply_scalar_default(tree, map, key, value, display);
    }
}

pub(crate) fn apply_scalar_default(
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

pub(crate) fn is_falsy_node(tree: &Tree, id: NodeId) -> bool {
    matches!(legacy_truthiness(tree, id), Some(Truthiness::Falsy))
}

pub(crate) fn legacy_truthiness(tree: &Tree, id: NodeId) -> Option<Truthiness> {
    Some(match tree.view(id)? {
        NodeView::Map(_) | NodeView::Array(_) => Truthiness::Truthy,
        NodeView::Undef => Truthiness::Falsy,
        NodeView::Scalar(scalar) if is_legacy_falsy_text(scalar.text) => Truthiness::Falsy,
        NodeView::Scalar(_) => Truthiness::Truthy,
    })
}

pub(crate) fn is_legacy_falsy_text(text: &str) -> bool {
    text.is_empty() || text == "0"
}

pub(crate) fn is_truthy_node(tree: &Tree, id: NodeId) -> bool {
    matches!(legacy_truthiness(tree, id), Some(Truthiness::Truthy))
}

pub(crate) fn ensure_child(
    tree: &mut Tree,
    parent: NodeId,
    key: &str,
    kind: ContainerKind,
) -> Option<NodeId> {
    let slot = ChildSlot::map_key(parent, key);
    if let Some(existing) = tree.slot_get(&slot) {
        return (tree.shape(existing) == Some(kind.shape())).then_some(existing);
    }
    // Invariant: callers only address the root or containers previously
    // checked by `ensure_child`.
    let container = tree.alloc_container(kind, None);
    let result = tree.slot_set(&slot, container);
    debug_assert!(
        result.is_ok(),
        "resolved configuration container {parent} must accept child '{key}'"
    );
    result.ok().map(|_| container)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct First;
    struct Second;
    struct Fails(&'static str);

    static FIRST: First = First;
    static SECOND: Second = Second;
    static FAILS_FIRST: Fails = Fails("first");
    static FAILS_SECOND: Fails = Fails("second");

    static ORDERED: [&dyn ConfigContribution; 2] = [&FIRST, &SECOND];
    static VALIDATING: [&dyn ConfigContribution; 2] = [&FIRST, &SECOND];
    static STOP_ON_ERROR: [&dyn ConfigContribution; 2] = [&FAILS_FIRST, &FAILS_SECOND];

    impl ConfigContribution for First {
        fn name(&self) -> &'static str {
            "first"
        }

        fn apply_defaults(&self, tree: &mut Tree, _context: &ResolveContext) {
            set_map_scalar(tree, tree.root(), "first", "1", ScalarDisplay::Number);
        }
    }

    impl ConfigContribution for Second {
        fn name(&self) -> &'static str {
            "second"
        }

        fn apply_defaults(&self, tree: &mut Tree, _context: &ResolveContext) {
            set_map_scalar(tree, tree.root(), "second", "2", ScalarDisplay::Number);
        }
    }

    impl ConfigContribution for Fails {
        fn name(&self) -> &'static str {
            "fails"
        }

        fn apply_defaults(&self, tree: &mut Tree, _context: &ResolveContext) {
            set_map_scalar(tree, tree.root(), self.0, "set", ScalarDisplay::Text);
        }

        fn validate(&self, _tree: &Tree) -> Result<(), Diagnostic> {
            Err(Diagnostic::new(
                Severity::Error,
                self.0,
                format!("{} failed", self.0),
                DiagnosticLocation::CommandLine,
            ))
        }
    }

    #[test]
    fn registry_applies_contributions_in_declared_order_and_reports_names() {
        let registry = ConfigRegistry::new(&ORDERED);
        assert_eq!(registry.names(), vec!["first", "second"]);

        let tree = registry.resolve(Tree::new(), &ResolveContext::new("version"));

        assert_eq!(tree.map_keys(tree.root()), vec!["first", "second"]);
        assert_eq!(
            tree.scalar_text(tree.map_get(tree.root(), "first").unwrap()),
            Some("1")
        );
        assert_eq!(
            tree.scalar_text(tree.map_get(tree.root(), "second").unwrap()),
            Some("2")
        );

        let failing = ConfigRegistry::new(&STOP_ON_ERROR);
        assert_eq!(failing.names(), vec!["fails", "fails"]);
        let resolved = failing.resolve(Tree::new(), &ResolveContext::new("version"));
        assert_eq!(resolved.map_keys(resolved.root()), vec!["first", "second"]);
        assert_eq!(
            resolved.scalar_text(resolved.map_get(resolved.root(), "first").unwrap()),
            Some("set")
        );
        assert_eq!(
            resolved.scalar_text(resolved.map_get(resolved.root(), "second").unwrap()),
            Some("set")
        );
    }

    #[test]
    fn registry_validates_in_order_and_stops_at_first_error() {
        let validating = ConfigRegistry::new(&VALIDATING);
        assert_eq!(validating.validate(&Tree::new()), Ok(()));

        let failing = ConfigRegistry::new(&STOP_ON_ERROR);
        let error = failing
            .validate(&Tree::new())
            .expect_err("first contribution must fail");
        assert_eq!(error.code, "first");
        assert_eq!(error.message, "first failed");
        assert_eq!(
            error,
            Diagnostic::new(
                Severity::Error,
                "first",
                "first failed",
                DiagnosticLocation::CommandLine,
            )
        );
    }

    #[test]
    fn diagnostic_display_uses_location_and_severity() {
        let file = Diagnostic::new(
            Severity::Error,
            "bad-value",
            "invalid value",
            DiagnosticLocation::File(Loc::new("daemon.conf", 4)),
        );
        assert_eq!(file.to_string(), "daemon.conf:4: error: invalid value");
        assert_eq!(file.code, "bad-value");

        let command = Diagnostic::new(
            Severity::Error,
            "bad-cli",
            "invalid option",
            DiagnosticLocation::CommandLine,
        );
        assert_eq!(command.to_string(), "command line: error: invalid option");
    }
}
