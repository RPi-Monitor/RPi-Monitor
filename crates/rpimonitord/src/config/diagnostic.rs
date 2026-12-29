use std::fmt;

use super::loader::{LoadEvent, LoadEventKind};
use super::tree::{Loc, NodeId, Tree};

/// Severity attached to a configuration diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Severity {
    Error,
}

impl fmt::Display for Severity {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Error => formatter.write_str("error"),
        }
    }
}

/// Stable machine-readable category of a configuration diagnostic.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiagnosticCode {
    OpenFailed,
    MissingInclude,
    InvalidIncludeTarget,
    IncludeCycle,
    MalformedLine,
    MalformedKey,
    ShapeConflict,
    InvalidShape,
    MissingKey,
    InvalidName,
    DuplicateName,
    InvalidRegex,
    InvalidInteger,
    InvalidRange,
    EmptyString,
    InvalidOid,
    InvalidRrdType,
    InvalidBound,
}

impl DiagnosticCode {
    /// Stable wire name used in structured diagnostics.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::OpenFailed => "config.open_failed",
            Self::MissingInclude => "config.missing_include",
            Self::InvalidIncludeTarget => "config.invalid_include_target",
            Self::IncludeCycle => "config.include_cycle",
            Self::MalformedLine => "config.malformed_line",
            Self::MalformedKey => "config.malformed_key",
            Self::ShapeConflict => "config.shape_conflict",
            Self::InvalidShape => "config.invalid_shape",
            Self::MissingKey => "config.missing_key",
            Self::InvalidName => "config.invalid_name",
            Self::DuplicateName => "config.duplicate_name",
            Self::InvalidRegex => "config.invalid_regex",
            Self::InvalidInteger => "config.invalid_integer",
            Self::InvalidRange => "config.invalid_range",
            Self::EmptyString => "config.empty_string",
            Self::InvalidOid => "config.invalid_oid",
            Self::InvalidRrdType => "config.invalid_rrd_type",
            Self::InvalidBound => "config.invalid_bound",
        }
    }
}

impl fmt::Display for DiagnosticCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(self.as_str())
    }
}

/// Provenance of a validated configuration value.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DiagnosticLocation {
    File(Loc),
    CommandLine,
}

/// Structured configuration error produced by the loader or a checker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Diagnostic {
    pub severity: Severity,
    pub code: DiagnosticCode,
    pub location: Option<DiagnosticLocation>,
    pub message: String,
}

impl Diagnostic {
    /// Build an error diagnostic with an explicit location.
    pub fn error(
        code: DiagnosticCode,
        location: Option<DiagnosticLocation>,
        message: impl Into<String>,
    ) -> Self {
        Self {
            severity: Severity::Error,
            code,
            location,
            message: message.into(),
        }
    }

    /// Build a diagnostic for `node`, using its file origin or command-line
    /// provenance when the node has no file origin.
    pub fn at_node(
        tree: &Tree,
        node: NodeId,
        code: DiagnosticCode,
        message: impl Into<String>,
    ) -> Self {
        let location = tree
            .origin(node)
            .cloned()
            .map(DiagnosticLocation::File)
            .unwrap_or(DiagnosticLocation::CommandLine);
        Self::error(code, Some(location), message)
    }
}

impl From<LoadEvent> for Diagnostic {
    fn from(event: LoadEvent) -> Self {
        let code = match event.kind {
            LoadEventKind::OpenFailed => DiagnosticCode::OpenFailed,
            LoadEventKind::MissingInclude => DiagnosticCode::MissingInclude,
            LoadEventKind::InvalidIncludeTarget => DiagnosticCode::InvalidIncludeTarget,
            LoadEventKind::IncludeCycle => DiagnosticCode::IncludeCycle,
            LoadEventKind::MalformedLine => DiagnosticCode::MalformedLine,
            LoadEventKind::MalformedKey => DiagnosticCode::MalformedKey,
            LoadEventKind::ShapeConflict => DiagnosticCode::ShapeConflict,
        };
        let location = event.loc.map(DiagnosticLocation::File);
        Self::error(code, location, event.message)
    }
}

/// Render a diagnostic as one text line.
///
/// A primary configuration open failure has no line location; its legacy
/// message is preserved without a prefix.
pub fn render(diagnostic: &Diagnostic) -> String {
    let severity = diagnostic.severity;
    match &diagnostic.location {
        Some(DiagnosticLocation::File(loc)) => {
            format!("{loc}: {severity}: {}", diagnostic.message)
        }
        Some(DiagnosticLocation::CommandLine) => {
            format!("command line: {severity}: {}", diagnostic.message)
        }
        None => diagnostic.message.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tree::ScalarDisplay;

    #[test]
    fn renders_file_command_line_and_fatal_legacy_locations() {
        let file = Diagnostic::error(
            DiagnosticCode::InvalidRange,
            Some(DiagnosticLocation::File(Loc::new("daemon.conf", 12))),
            "invalid daemon.port",
        );
        assert_eq!(render(&file), "daemon.conf:12: error: invalid daemon.port");

        let cli = Diagnostic::error(
            DiagnosticCode::InvalidRange,
            Some(DiagnosticLocation::CommandLine),
            "invalid daemon.port",
        );
        assert_eq!(render(&cli), "command line: error: invalid daemon.port");

        let legacy = Diagnostic::error(
            DiagnosticCode::OpenFailed,
            None,
            "Error while openning configuration file \"/missing.conf\" because No such file or directory (os error 2)",
        );
        assert_eq!(
            render(&legacy),
            "Error while openning configuration file \"/missing.conf\" because No such file or directory (os error 2)"
        );
    }

    #[test]
    fn at_node_uses_file_origin_or_command_line_provenance() {
        let mut tree = Tree::new();
        let root = tree.root();
        let origin = Loc::new("config.conf", 5);
        let from_file = tree.alloc_scalar("bad", ScalarDisplay::Text, Some(origin.clone()));
        let from_cli = tree.alloc_scalar("bad", ScalarDisplay::Text, None);
        tree.map_insert(root, "file", from_file).unwrap();
        tree.map_insert(root, "cli", from_cli).unwrap();

        assert_eq!(
            Diagnostic::at_node(&tree, from_file, DiagnosticCode::InvalidName, "bad name").location,
            Some(DiagnosticLocation::File(origin))
        );
        assert_eq!(
            Diagnostic::at_node(&tree, from_cli, DiagnosticCode::InvalidName, "bad name").location,
            Some(DiagnosticLocation::CommandLine)
        );
    }

    #[test]
    fn converts_loader_events_to_stable_codes_and_locations() {
        let cases = [
            (LoadEventKind::OpenFailed, DiagnosticCode::OpenFailed),
            (
                LoadEventKind::MissingInclude,
                DiagnosticCode::MissingInclude,
            ),
            (
                LoadEventKind::InvalidIncludeTarget,
                DiagnosticCode::InvalidIncludeTarget,
            ),
            (LoadEventKind::IncludeCycle, DiagnosticCode::IncludeCycle),
            (LoadEventKind::MalformedLine, DiagnosticCode::MalformedLine),
            (LoadEventKind::MalformedKey, DiagnosticCode::MalformedKey),
            (LoadEventKind::ShapeConflict, DiagnosticCode::ShapeConflict),
        ];

        for (kind, expected) in cases {
            let loc = Loc::new("config.conf", 3);
            let diagnostic = Diagnostic::from(LoadEvent {
                kind,
                loc: Some(loc.clone()),
                message: "broken".to_string(),
            });
            assert_eq!(diagnostic.severity, Severity::Error);
            assert_eq!(diagnostic.code, expected);
            assert_eq!(diagnostic.code.as_str(), expected.as_str());
            assert_eq!(diagnostic.location, Some(DiagnosticLocation::File(loc)));
            assert_eq!(diagnostic.message, "broken");
        }

        let open_failure = Diagnostic::from(LoadEvent {
            kind: LoadEventKind::OpenFailed,
            loc: None,
            message: "Error while openning configuration file \"/x\" because denied".to_string(),
        });
        assert_eq!(open_failure.location, None);
        assert_eq!(
            render(&open_failure),
            "Error while openning configuration file \"/x\" because denied"
        );
        assert_eq!(Severity::Error.to_string(), "error");
        assert_eq!(DiagnosticCode::InvalidOid.to_string(), "config.invalid_oid");
    }
}
