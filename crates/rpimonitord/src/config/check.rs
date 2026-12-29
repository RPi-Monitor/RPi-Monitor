use super::contribution::ConfigRegistry;
use super::diagnostic::Diagnostic;
use super::tree::Tree;

/// Result of running the strict configuration checker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    Valid,
    Invalid(Diagnostic),
}

impl Verdict {
    /// Return whether the checked configuration is valid.
    pub fn is_valid(&self) -> bool {
        matches!(self, Self::Valid)
    }

    /// Return the first error diagnostic, if any.
    pub fn diagnostic(&self) -> Option<&Diagnostic> {
        match self {
            Self::Valid => None,
            Self::Invalid(diagnostic) => Some(diagnostic),
        }
    }
}

/// Run contributions in registry order and stop at the first diagnostic.
pub fn check(tree: &Tree, registry: &ConfigRegistry) -> Verdict {
    for contribution in registry.contributions() {
        if let Err(diagnostic) = contribution.validate(tree) {
            return Verdict::Invalid(diagnostic);
        }
    }
    Verdict::Valid
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::contribution::ConfigContribution;
    use crate::config::diagnostic::DiagnosticCode;

    struct Failing {
        message: &'static str,
    }

    impl ConfigContribution for Failing {
        fn validate(&self, _tree: &Tree) -> Result<(), Diagnostic> {
            Err(Diagnostic::error(
                DiagnosticCode::InvalidName,
                None,
                self.message,
            ))
        }
    }

    struct Passing;

    impl ConfigContribution for Passing {}

    #[test]
    fn production_registry_checks_localized_values_without_mutating_the_tree() {
        use crate::config::diagnostic::DiagnosticLocation;
        use crate::config::tree::{Loc, ScalarDisplay};
        use crate::modules::config_registry;

        let registry = config_registry();
        let mut tree = Tree::new();
        let root = tree.root();
        let daemon = tree.alloc_map(None);
        let port = tree.alloc_scalar("0", ScalarDisplay::Number, Some(Loc::new("daemon.conf", 4)));
        tree.map_insert(daemon, "port", port).unwrap();
        tree.map_insert(root, "daemon", daemon).unwrap();
        let before = tree.clone();

        let verdict = check(&tree, &registry);

        assert_eq!(tree, before);
        let diagnostic = verdict.diagnostic().expect("invalid port is rejected");
        assert_eq!(
            diagnostic.location,
            Some(DiagnosticLocation::File(Loc::new("daemon.conf", 4)))
        );
        assert_eq!(
            crate::config::diagnostic::render(diagnostic),
            "daemon.conf:4: error: daemon.port must be between 1 and 65535"
        );
    }

    #[test]
    fn production_registry_reports_command_line_provenance_for_unprovenanced_values() {
        use crate::config::diagnostic::DiagnosticLocation;
        use crate::config::tree::ScalarDisplay;
        use crate::modules::config_registry;

        let registry = config_registry();
        let mut tree = Tree::new();
        let root = tree.root();
        let daemon = tree.alloc_map(None);
        let port = tree.alloc_scalar("invalid", ScalarDisplay::Number, None);
        tree.map_insert(daemon, "port", port).unwrap();
        tree.map_insert(root, "daemon", daemon).unwrap();

        let verdict = check(&tree, &registry);

        let diagnostic = verdict.diagnostic().expect("invalid port is rejected");
        assert_eq!(diagnostic.location, Some(DiagnosticLocation::CommandLine));
        assert_eq!(
            crate::config::diagnostic::render(diagnostic),
            "command line: error: daemon.port must be an integer"
        );
    }

    #[test]
    fn resolved_empty_tree_and_shipped_templates_pass_the_production_check() {
        use std::fs;
        use std::path::{Path, PathBuf};

        use tempfile::TempDir;

        use crate::config::loader::{load_files, resolve, ResolveContext};
        use crate::modules::config_registry;

        let registry = config_registry();
        let resolved = resolve(Tree::new(), &ResolveContext::new("test-version"), &registry);
        let verdict = check(&resolved, &registry);
        assert!(verdict.is_valid(), "empty tree: {:?}", verdict.diagnostic());

        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let source_root = manifest_dir.join("../../src/etc/rpimonitor");
        let fixture = TempDir::new().expect("create test fixture directory");
        let local_root = fixture.path().to_path_buf();
        let mut sources = vec![PathBuf::from("daemon.conf")];
        for entry in fs::read_dir(source_root.join("template")).expect("read templates") {
            let entry = entry.expect("read template entry");
            let path = entry.path();
            if path.extension().and_then(|value| value.to_str()) == Some("conf") {
                sources.push(PathBuf::from("template").join(entry.file_name()));
            }
        }
        for relative in &sources {
            let content = fs::read_to_string(source_root.join(relative)).expect("read template");
            let rewritten = content.replace(
                "include=/etc/rpimonitor/",
                &format!("include={}/", local_root.display()),
            );
            let destination = local_root.join(relative);
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent).expect("create template directory");
            }
            fs::write(destination, rewritten).expect("write template");
        }
        assert!(sources.len() > 1);
        for relative in &sources {
            let path = local_root.join(relative);
            let outcome = load_files([&path]);
            assert!(
                outcome.events.is_empty(),
                "{} failed to load: {:?}",
                relative.display(),
                outcome.events
            );
            let resolved = resolve(
                outcome.tree,
                &ResolveContext::new("test-version"),
                &registry,
            );
            let verdict = check(&resolved, &registry);
            assert!(
                verdict.is_valid(),
                "{} failed strict validation: {:?}",
                relative.display(),
                verdict.diagnostic().map(crate::config::diagnostic::render)
            );
        }
    }

    #[test]
    fn check_is_valid_when_contributions_pass() {
        static ONE: Passing = Passing;
        static TWO: Passing = Passing;
        static CONTRIBUTIONS: [&'static dyn ConfigContribution; 2] = [&ONE, &TWO];
        let verdict = check(&Tree::new(), &ConfigRegistry::new(&CONTRIBUTIONS));

        assert_eq!(verdict, Verdict::Valid);
        assert!(verdict.is_valid());
        assert_eq!(verdict.diagnostic(), None);
    }

    #[test]
    fn check_stops_at_the_first_error_in_registry_order() {
        static PASSING: Passing = Passing;
        static FIRST: Failing = Failing { message: "first" };
        static SECOND: Failing = Failing { message: "second" };
        static ORDERED: [&'static dyn ConfigContribution; 3] = [&PASSING, &FIRST, &SECOND];

        let verdict = check(&Tree::new(), &ConfigRegistry::new(&ORDERED));

        assert!(!verdict.is_valid());
        let diagnostic = verdict
            .diagnostic()
            .expect("invalid verdict has diagnostic");
        assert_eq!(diagnostic.message, "first");
        assert_eq!(diagnostic.code, DiagnosticCode::InvalidName);
    }
}
