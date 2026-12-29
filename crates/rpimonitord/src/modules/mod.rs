mod core_config;
mod rrd_config;
mod snmp_config;
mod status_config;

use crate::config::contribution::{ConfigContribution, ConfigRegistry};

use self::core_config::CoreContribution;
use self::rrd_config::RrdContribution;
use self::snmp_config::SnmpContribution;
use self::status_config::StatusContribution;

static CORE_CONTRIBUTION: CoreContribution = CoreContribution;
static STATUS_CONTRIBUTION: StatusContribution = StatusContribution;
static SNMP_CONTRIBUTION: SnmpContribution = SnmpContribution;
static RRD_CONTRIBUTION: RrdContribution = RrdContribution;

static CONFIG_CONTRIBUTIONS: [&'static dyn ConfigContribution; 4] = [
    &CORE_CONTRIBUTION,
    &STATUS_CONTRIBUTION,
    &SNMP_CONTRIBUTION,
    &RRD_CONTRIBUTION,
];

pub(crate) fn config_registry() -> ConfigRegistry {
    ConfigRegistry::new(&CONFIG_CONTRIBUTIONS)
}
