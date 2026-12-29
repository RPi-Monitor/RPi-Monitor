use super::diagnostic::Diagnostic;
use super::loader::ResolveContext;
use super::tree::Tree;

/// Feature-owned configuration defaults and strict validation rules.
///
/// Contributions are pure and applied in registry order. Implementations
/// override only the operations they own.
pub trait ConfigContribution: Sync {
    /// Apply owned defaults and derived fields in place.
    fn apply_defaults(&self, _tree: &mut Tree, _context: &ResolveContext) {}

    /// Validate owned fields without mutating the tree.
    fn validate(&self, _tree: &Tree) -> Result<(), Diagnostic> {
        Ok(())
    }
}

/// Ordered, static list of configuration contributions.
#[derive(Clone, Copy)]
pub struct ConfigRegistry {
    contributions: &'static [&'static dyn ConfigContribution],
}

impl ConfigRegistry {
    /// Build a registry over a static ordered list of contributions.
    pub const fn new(contributions: &'static [&'static dyn ConfigContribution]) -> Self {
        Self { contributions }
    }

    /// Return the contributions in registration order.
    pub fn contributions(&self) -> &'static [&'static dyn ConfigContribution] {
        self.contributions
    }

    /// Apply defaults from every contribution in registration order.
    pub fn apply_defaults(&self, tree: &mut Tree, context: &ResolveContext) {
        for contribution in self.contributions {
            contribution.apply_defaults(tree, context);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tree::ScalarDisplay;

    struct Mark(&'static str);

    impl ConfigContribution for Mark {
        fn apply_defaults(&self, tree: &mut Tree, _context: &ResolveContext) {
            let root = tree.root();
            let value = tree.alloc_scalar(self.0, ScalarDisplay::Text, None);
            tree.map_insert(root, self.0, value).unwrap();
        }
    }

    struct Empty;

    impl ConfigContribution for Empty {}

    fn insert(tree: &mut Tree, value: &str, key: &str) {
        let root = tree.root();
        let node = tree.alloc_scalar(value, ScalarDisplay::Text, None);
        tree.map_insert(root, key, node).unwrap();
    }

    #[test]
    fn registry_applies_contributions_in_order_and_default_methods_are_noops() {
        static FIRST: Mark = Mark("first");
        static EMPTY: Empty = Empty;
        static SECOND: Mark = Mark("second");
        static CONTRIBUTIONS: [&'static dyn ConfigContribution; 3] = [&FIRST, &EMPTY, &SECOND];

        let registry = ConfigRegistry::new(&CONTRIBUTIONS);
        assert_eq!(registry.contributions().len(), 3);
        let mut tree = Tree::new();
        insert(&mut tree, "existing", "unchanged");
        let before = tree.clone();

        registry.apply_defaults(&mut tree, &ResolveContext::new("version"));

        assert_eq!(
            tree.map_keys(tree.root()),
            vec!["unchanged", "first", "second"]
        );
        assert_ne!(tree, before);
        assert!(EMPTY.validate(&tree).is_ok());
    }
}
