use std::path::PathBuf;

use clap::{Arg, ArgAction, ArgMatches, Command};

use crate::config::tree::{ScalarDisplay, Tree, TreeError};

const DEFAULT_CONFIG_FILES: [&str; 2] =
    ["/etc/rpimonitor/data.conf", "/etc/rpimonitor/daemon.conf"];

pub(crate) fn print_help() {
    eprintln!(
        r#"NAME
  rpimonitord

USAGE
  rpimonitord [-a address][ -b pidfile][[-c configuration_file]...]
     [-d delay][-h][-k][-l logfile][-m][-n][-p port][-r][-s][-t timeout]
     [-v[v[...]]][-V]

DESCRIPTION
  rpimonitord is designed to extract data from GNU/Linux system and
  store statistic into RRD. rpimonitord embed a web server allowing
  to display current status and statistics.

OPTIONS
  -a, --addr        Web server bind address (Default: 0.0.0.0)
  -b, --background  Define the pid file when run in background
  -c, --conf        Define the configuration file
  -d, --delay       Delay between check ins seconds (Default: 10)
  -h, --help        Shows this help and exit
  -i, --interactive Interactive configuration helper
  -k, --keep        Keep log file (Default: logfile is delete at each start)
  -l, --logfile     Logfile (ex: /var/log/rpimonitor.log)
  -m, --mib         Get MIB for current configuration
  -n, --noserver    Don't start embeded web server
  -p, --port        Web server port (Default: 8888)
  -r, --readonly    Read only mode. Do not generate json nor RRD.
  -s, --show        Show configuration as JSON and exit
  -t, --timeout     KPI read timeout in seconds (Default: 5)
  -v, --verbose     Defines log level
  -V, --Version     Show version and exit

RAW DATA ACCESS
  Once RPi-Monitor is started the data representing the current status
  are available in json format and can be downloaded from the root of
  the web interface (ex: http://RPiAddress:8888/static.json)
    static.json:    Static information extracted at startup
    dynamic.json:   Current values of dynamic information extracted
    menu.json:      Description of menus when multiple pages are configured
"#
    );
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct CliOptions {
    pub(crate) config_files: Vec<String>,
    pub(crate) daemon: DaemonOverrides,
    pub(crate) background: bool,
    pub(crate) show: bool,
    pub(crate) verbosity: usize,
    pub(crate) help: bool,
    pub(crate) version: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct DaemonOverrides {
    pub(crate) addr: Option<String>,
    pub(crate) delay: Option<String>,
    pub(crate) port: Option<String>,
    pub(crate) timeout: Option<String>,
    pub(crate) logfile: Option<String>,
    pub(crate) noserver: u32,
    pub(crate) readonly: u32,
    pub(crate) keeplogfile: u32,
}

impl DaemonOverrides {
    fn is_empty(&self) -> bool {
        self.addr.is_none()
            && self.delay.is_none()
            && self.port.is_none()
            && self.timeout.is_none()
            && self.logfile.is_none()
            && self.noserver == 0
            && self.readonly == 0
            && self.keeplogfile == 0
    }
}

fn value_arg(name: &'static str) -> Arg {
    Arg::new(name)
        .action(ArgAction::Append)
        .allow_hyphen_values(true)
}

fn count_flag(name: &'static str) -> Arg {
    Arg::new(name).action(ArgAction::Count)
}

fn cli_command() -> Command {
    Command::new("rpimonitord")
        .disable_help_flag(true)
        .disable_version_flag(true)
        .arg(count_flag("help").short('h').long("help"))
        .arg(count_flag("version").short('V').long("Version"))
        .arg(value_arg("conf").short('c').long("conf"))
        .arg(value_arg("addr").short('a').long("addr"))
        .arg(value_arg("background").short('b').long("background"))
        .arg(value_arg("delay").short('d').long("delay"))
        .arg(count_flag("keep").short('k').long("keep"))
        .arg(value_arg("logfile").short('l').long("logfile"))
        .arg(count_flag("mib").short('m').long("mib"))
        .arg(count_flag("noserver").short('n').long("noserver"))
        .arg(value_arg("port").short('p').long("port"))
        .arg(count_flag("readonly").short('r').long("readonly"))
        .arg(count_flag("show").short('s').long("show"))
        .arg(value_arg("timeout").short('t').long("timeout"))
        .arg(count_flag("verbose").short('v').long("verbose"))
        .arg(count_flag("interactive").short('i').long("interactive"))
}

fn last_value(matches: &ArgMatches, id: &str) -> Option<String> {
    matches
        .get_many::<String>(id)
        .and_then(|mut values| values.next_back())
        .cloned()
}

fn normalize_legacy_options(args: &[String]) -> Vec<String> {
    args.iter()
        .map(|arg| match arg.as_str() {
            "-help" => "--help".to_string(),
            "-Version" => "--Version".to_string(),
            _ => arg.clone(),
        })
        .collect()
}

pub(crate) fn parse_cli(args: &[String]) -> Result<CliOptions, clap::Error> {
    let normalized = normalize_legacy_options(args);
    let matches = cli_command().try_get_matches_from(
        std::iter::once("rpimonitord").chain(normalized.iter().map(String::as_str)),
    )?;

    let config_files = match matches.get_many::<String>("conf") {
        Some(values) => values.cloned().collect(),
        None => Vec::new(),
    };
    let daemon = DaemonOverrides {
        addr: last_value(&matches, "addr"),
        delay: last_value(&matches, "delay"),
        port: last_value(&matches, "port"),
        timeout: last_value(&matches, "timeout"),
        logfile: last_value(&matches, "logfile"),
        noserver: u32::from(matches.get_count("noserver")),
        readonly: u32::from(matches.get_count("readonly")),
        keeplogfile: u32::from(matches.get_count("keep")),
    };

    Ok(CliOptions {
        config_files,
        daemon,
        background: matches.get_many::<String>("background").is_some(),
        show: matches.get_count("show") > 0,
        verbosity: usize::from(matches.get_count("verbose")),
        help: matches.get_count("help") > 0,
        version: matches.get_count("version") > 0,
    })
}

pub(crate) fn configuration_paths(options: &CliOptions) -> Vec<PathBuf> {
    if options.config_files.is_empty() {
        DEFAULT_CONFIG_FILES.iter().map(PathBuf::from).collect()
    } else {
        options.config_files.iter().map(PathBuf::from).collect()
    }
}

pub(crate) fn apply_overrides(tree: &mut Tree, options: &CliOptions) -> Result<(), TreeError> {
    if !options.daemon.is_empty() {
        let daemon = ensure_daemon(tree)?;
        let overrides = &options.daemon;
        insert_if_absent(
            tree,
            daemon,
            "addr",
            overrides.addr.as_deref(),
            ScalarDisplay::Text,
        )?;
        insert_if_absent(
            tree,
            daemon,
            "delay",
            overrides.delay.as_deref(),
            ScalarDisplay::Text,
        )?;
        insert_if_absent(
            tree,
            daemon,
            "port",
            overrides.port.as_deref(),
            ScalarDisplay::Text,
        )?;
        insert_if_absent(
            tree,
            daemon,
            "timeout",
            overrides.timeout.as_deref(),
            ScalarDisplay::Text,
        )?;
        insert_if_absent(
            tree,
            daemon,
            "logfile",
            overrides.logfile.as_deref(),
            ScalarDisplay::Text,
        )?;
        insert_flag_if_set(tree, daemon, "noserver", overrides.noserver)?;
        insert_flag_if_set(tree, daemon, "readonly", overrides.readonly)?;
        insert_flag_if_set(tree, daemon, "keeplogfile", overrides.keeplogfile)?;
    }
    let root = tree.root();
    if tree.map_get(root, "show").is_none() {
        let value = tree.alloc_scalar("1", ScalarDisplay::Number, None);
        tree.map_insert(root, "show", value)?;
    }
    Ok(())
}

fn ensure_daemon(tree: &mut Tree) -> Result<usize, TreeError> {
    let root = tree.root();
    match tree.map_get(root, "daemon") {
        Some(id) if tree.is_map(id) => Ok(id),
        Some(id) => Err(TreeError::NotAMap(id)),
        None => {
            let id = tree.alloc_map(None);
            tree.map_insert(root, "daemon", id)?;
            Ok(id)
        }
    }
}

fn insert_if_absent(
    tree: &mut Tree,
    map: usize,
    key: &str,
    value: Option<&str>,
    display: ScalarDisplay,
) -> Result<(), TreeError> {
    let Some(text) = value else {
        return Ok(());
    };
    if tree.map_get(map, key).is_some() {
        return Ok(());
    }
    let scalar = tree.alloc_scalar(text, display, None);
    tree.map_insert(map, key, scalar)?;
    Ok(())
}

fn insert_flag_if_set(tree: &mut Tree, map: usize, key: &str, count: u32) -> Result<(), TreeError> {
    if count == 0 || tree.map_get(map, key).is_some() {
        return Ok(());
    }
    let scalar = tree.alloc_scalar(count.to_string(), ScalarDisplay::Number, None);
    tree.map_insert(map, key, scalar)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|arg| arg.to_string()).collect()
    }

    #[test]
    fn parses_show_configuration_and_readonly_aliases() {
        let options = parse_cli(&strings(&[
            "-c",
            "first.conf",
            "--conf",
            "second.conf",
            "-a",
            "127.0.0.1",
            "--delay",
            "-1",
            "-n",
            "-r",
            "-s",
            "-vv",
        ]))
        .expect("valid options");

        assert_eq!(
            options,
            CliOptions {
                config_files: vec!["first.conf".to_string(), "second.conf".to_string()],
                daemon: DaemonOverrides {
                    addr: Some("127.0.0.1".to_string()),
                    delay: Some("-1".to_string()),
                    port: None,
                    timeout: None,
                    logfile: None,
                    noserver: 1,
                    readonly: 1,
                    keeplogfile: 0,
                },
                background: false,
                show: true,
                verbosity: 2,
                help: false,
                version: false,
            }
        );

        let long = parse_cli(&strings(&["--show", "--readonly", "--keep"])).expect("valid options");
        assert!(long.show);
        assert_eq!(long.daemon.readonly, 1);
        assert_eq!(long.daemon.keeplogfile, 1);
    }

    #[test]
    fn later_value_options_replace_earlier_ones() {
        let options = parse_cli(&strings(&[
            "-a",
            "127.0.0.1",
            "--addr",
            "0.0.0.0",
            "-p",
            "8888",
            "--port",
            "9999",
            "-l",
            "first.log",
            "--logfile",
            "second.log",
        ]))
        .expect("valid options");

        assert_eq!(options.daemon.addr.as_deref(), Some("0.0.0.0"));
        assert_eq!(options.daemon.port.as_deref(), Some("9999"));
        assert_eq!(options.daemon.logfile.as_deref(), Some("second.log"));
    }

    #[test]
    fn help_version_and_compound_verbose_flags_are_parsed() {
        let help = parse_cli(&strings(&["-h"])).expect("help flag");
        assert!(help.help);
        assert!(!help.version);

        let version = parse_cli(&strings(&["-V"])).expect("version flag");
        assert!(version.version);

        let legacy_help = parse_cli(&strings(&["-help"])).expect("legacy help flag");
        assert!(legacy_help.help);

        let legacy_version = parse_cli(&strings(&["-Version"])).expect("legacy version flag");
        assert!(legacy_version.version);

        let verbose = parse_cli(&strings(&["-vvv"])).expect("verbose flag");
        assert_eq!(verbose.verbosity, 3);
    }

    #[test]
    fn value_options_consume_their_argument_before_show_is_parsed() {
        let options = parse_cli(&strings(&["-b", "-s", "-s"])).expect("valid options");
        assert!(options.background);
        assert!(options.show);

        let error = parse_cli(&strings(&["-c"])).expect_err("missing configuration path");
        assert!(error.to_string().contains("--conf"));
    }
}
