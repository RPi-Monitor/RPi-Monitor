pub mod core;
pub mod daemon_config;
pub mod postprocess;
pub mod rrd;
pub mod snmp;
pub mod status;

use crate::config::contribution::{ConfigContribution, ConfigRegistry};

static CONTRIBUTIONS: [&dyn ConfigContribution; 6] = [
    &core::CoreContribution,
    &daemon_config::DaemonConfigContribution,
    &postprocess::PostprocessContribution,
    &status::StatusContribution,
    &snmp::SnmpContribution,
    &rrd::RrdContribution,
];

pub fn config_registry() -> ConfigRegistry {
    ConfigRegistry::new(&CONTRIBUTIONS)
}

#[cfg(test)]
mod tests;
