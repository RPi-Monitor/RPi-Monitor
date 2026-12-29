use crate::config::contribution::ConfigContribution;
use crate::config::diagnostic::{Diagnostic, DiagnosticCode};
use crate::config::loader::{apply_map_defaults, ensure_child, ResolveContext};
use crate::config::tree::{ContainerKind, NodeId, ScalarDisplay, Tree};

const SNMP_DEFAULTS: [(&str, &str, ScalarDisplay); 10] = [
    ("rootoid", ".1.3.6.1.4.1", ScalarDisplay::Text),
    ("enterpriseoid", "54321", ScalarDisplay::Number),
    ("rpimonitoroid", "42", ScalarDisplay::Number),
    ("mibname", "RPIMONITOR-MIB", ScalarDisplay::Text),
    ("lastupdate", "201802030000Z", ScalarDisplay::Text),
    ("moduleidentity", "rpi-experiences", ScalarDisplay::Text),
    ("organisation", "RPi-Monitor", ScalarDisplay::Text),
    (
        "contactionfo",
        "http://rpi-experiences.blogspot.fr/",
        ScalarDisplay::Text,
    ),
    ("description", "description", ScalarDisplay::Text),
    ("revision", "201802030000Z", ScalarDisplay::Text),
];

pub(crate) struct SnmpContribution;

impl ConfigContribution for SnmpContribution {
    fn apply_defaults(&self, tree: &mut Tree, _context: &ResolveContext) {
        let root = tree.root();
        if let Some(snmp) = ensure_child(tree, root, "snmpagent", ContainerKind::Map) {
            apply_map_defaults(tree, snmp, &SNMP_DEFAULTS);
        }
    }

    fn validate(&self, tree: &Tree) -> Result<(), Diagnostic> {
        let Some(snmp) = tree.map_get(tree.root(), "snmpagent") else {
            return Ok(());
        };
        if !tree.is_map(snmp) {
            return Err(Diagnostic::at_node(
                tree,
                snmp,
                DiagnosticCode::InvalidShape,
                "snmpagent must be a map",
            ));
        }

        validate_non_negative_integer(tree, snmp, "enterpriseoid")?;
        validate_non_negative_integer(tree, snmp, "rpimonitoroid")?;

        if let Some(rootoid) = tree.map_get(snmp, "rootoid") {
            let Some(text) = tree.scalar_text(rootoid) else {
                return Err(Diagnostic::at_node(
                    tree,
                    rootoid,
                    DiagnosticCode::InvalidShape,
                    "snmpagent.rootoid must be a string",
                ));
            };
            if !is_valid_dotted_oid(text) {
                return Err(Diagnostic::at_node(
                    tree,
                    rootoid,
                    DiagnosticCode::InvalidOid,
                    format!("snmpagent.rootoid '{text}' must be a dotted OID"),
                ));
            }
        }

        for field in [
            "mibname",
            "lastupdate",
            "moduleidentity",
            "organisation",
            "contactionfo",
            "description",
            "revision",
        ] {
            validate_non_empty_string(tree, snmp, field)?;
        }
        Ok(())
    }
}

fn validate_non_negative_integer(tree: &Tree, map: NodeId, field: &str) -> Result<(), Diagnostic> {
    let Some(node) = tree.map_get(map, field) else {
        return Ok(());
    };
    let name = format!("snmpagent.{field}");
    let Some(text) = tree.scalar_text(node) else {
        return Err(Diagnostic::at_node(
            tree,
            node,
            DiagnosticCode::InvalidShape,
            format!("{name} must be a scalar integer"),
        ));
    };
    let value = text.parse::<i64>().map_err(|_| {
        Diagnostic::at_node(
            tree,
            node,
            DiagnosticCode::InvalidInteger,
            format!("{name} must be an integer"),
        )
    })?;
    if value < 0 {
        return Err(Diagnostic::at_node(
            tree,
            node,
            DiagnosticCode::InvalidRange,
            format!("{name} must be >= 0"),
        ));
    }
    Ok(())
}

fn validate_non_empty_string(tree: &Tree, map: NodeId, field: &str) -> Result<(), Diagnostic> {
    let Some(node) = tree.map_get(map, field) else {
        return Ok(());
    };
    let name = format!("snmpagent.{field}");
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

fn is_valid_dotted_oid(text: &str) -> bool {
    let body = text.strip_prefix('.').unwrap_or(text);
    !body.is_empty()
        && body.split('.').all(|part| {
            !part.is_empty()
                && part.bytes().all(|byte| byte.is_ascii_digit())
                && part.parse::<u32>().is_ok()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::tree::Loc;

    fn snmp_tree(fields: &[(&str, &str)]) -> Tree {
        let mut tree = Tree::new();
        let root = tree.root();
        let snmp = tree.alloc_map(None);
        tree.map_insert(root, "snmpagent", snmp).unwrap();
        for (key, value) in fields {
            let node = tree.alloc_scalar(
                *value,
                ScalarDisplay::Text,
                Some(Loc::new("config.conf", 1)),
            );
            tree.map_insert(snmp, *key, node).unwrap();
        }
        tree
    }

    fn assert_invalid(tree: &Tree, code: DiagnosticCode, message_part: &str) {
        let diagnostic = SnmpContribution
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
    fn snmp_oid_integers_and_strings_are_validated() {
        let valid = snmp_tree(&[
            ("enterpriseoid", "0"),
            ("rpimonitoroid", "42"),
            ("rootoid", ".1.3.6.1.4.1"),
            ("mibname", "MIB"),
            ("lastupdate", "now"),
            ("moduleidentity", "id"),
            ("organisation", "org"),
            ("contactionfo", "mail"),
            ("description", "desc"),
            ("revision", "rev"),
            ("unknown", ""),
        ]);
        assert!(SnmpContribution.validate(&valid).is_ok());
        assert!(SnmpContribution.validate(&Tree::new()).is_ok());

        for rootoid in ["1.3.6", "0", ".1.2.3"] {
            let tree = snmp_tree(&[("rootoid", rootoid)]);
            assert!(
                SnmpContribution.validate(&tree).is_ok(),
                "rootoid={rootoid}"
            );
        }
        for rootoid in ["", ".", "1..2", "1.2.", ".1.", "abc", "1.a", "4294967296"] {
            let tree = snmp_tree(&[("rootoid", rootoid)]);
            assert_invalid(&tree, DiagnosticCode::InvalidOid, "snmpagent.rootoid");
        }

        for (field, value, code) in [
            ("enterpriseoid", "-1", DiagnosticCode::InvalidRange),
            ("enterpriseoid", "abc", DiagnosticCode::InvalidInteger),
            ("rpimonitoroid", "-2", DiagnosticCode::InvalidRange),
            ("rpimonitoroid", "abc", DiagnosticCode::InvalidInteger),
        ] {
            let tree = snmp_tree(&[(field, value)]);
            assert_invalid(&tree, code, &format!("snmpagent.{field}"));
        }

        for field in [
            "mibname",
            "lastupdate",
            "moduleidentity",
            "organisation",
            "contactionfo",
            "description",
            "revision",
        ] {
            let tree = snmp_tree(&[(field, "")]);
            assert_invalid(
                &tree,
                DiagnosticCode::EmptyString,
                &format!("snmpagent.{field}"),
            );
        }
    }

    #[test]
    fn snmp_container_and_scalar_shapes_are_checked() {
        for (field, code) in [
            ("enterpriseoid", DiagnosticCode::InvalidShape),
            ("rootoid", DiagnosticCode::InvalidShape),
            ("description", DiagnosticCode::InvalidShape),
        ] {
            let mut tree = Tree::new();
            let root = tree.root();
            let snmp = tree.alloc_map(None);
            let container = tree.alloc_map(None);
            tree.map_insert(snmp, field, container).unwrap();
            tree.map_insert(root, "snmpagent", snmp).unwrap();
            assert_invalid(&tree, code, &format!("snmpagent.{field}"));
        }

        let mut tree = Tree::new();
        let root = tree.root();
        let snmp = tree.alloc_scalar("oops", ScalarDisplay::Text, None);
        tree.map_insert(root, "snmpagent", snmp).unwrap();
        assert_invalid(
            &tree,
            DiagnosticCode::InvalidShape,
            "snmpagent must be a map",
        );
    }
}
