use crate::config::contribution::{
    apply_defaults, ensure_child, ConfigContribution, ResolveContext,
};
use crate::config::tree::{ContainerKind, ScalarDisplay, Tree};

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

pub struct SnmpContribution;

impl ConfigContribution for SnmpContribution {
    fn name(&self) -> &'static str {
        "snmp"
    }

    fn apply_defaults(&self, tree: &mut Tree, _context: &ResolveContext) {
        let root = tree.root();
        let Some(snmp) = ensure_child(tree, root, "snmpagent", ContainerKind::Map) else {
            return;
        };
        apply_defaults(tree, snmp, &SNMP_DEFAULTS);
    }
}
