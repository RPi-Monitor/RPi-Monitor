use std::fs;
use std::io::{self, Write};
use std::path::Path;

use chrono::{Datelike, Local, NaiveDateTime, Timelike};

use crate::cli::{self, CliOptions};
use crate::config::dumper;
use crate::config::loader::{self, Accounts, LoadEvent, ResolveContext};
use crate::config::tree::{Tree, TreeError};
use crate::modules::config_registry;

#[derive(Debug, thiserror::Error)]
pub(crate) enum CommandError {
    #[error("{0}")]
    Load(LoadEvent),
    #[error("configuration error: {0}")]
    Tree(TreeError),
    #[error(transparent)]
    Dumper(#[from] dumper::DumperError),
    #[error("Can't write to {path}: {error}")]
    LogFile {
        path: String,
        #[source]
        error: io::Error,
    },
    #[error("I/O error: {0}")]
    Output(#[source] io::Error),
}

impl From<LoadEvent> for CommandError {
    fn from(event: LoadEvent) -> Self {
        Self::Load(event)
    }
}

impl From<TreeError> for CommandError {
    fn from(error: TreeError) -> Self {
        Self::Tree(error)
    }
}

fn load_configuration(options: &CliOptions) -> Result<Tree, CommandError> {
    let mut outcome = loader::load_files(cli::configuration_paths(options));
    if let Some(event) = outcome.events.into_iter().next() {
        return Err(CommandError::Load(event));
    }
    cli::apply_overrides(&mut outcome.tree, options)?;
    Ok(outcome.tree)
}

fn host_accounts() -> Accounts {
    let passwd = fs::read_to_string("/etc/passwd").unwrap_or_default();
    let group = fs::read_to_string("/etc/group").unwrap_or_default();
    accounts_from_sources(&passwd, &group)
}

fn accounts_from_sources(passwd: &str, group: &str) -> Accounts {
    let mut accounts = Accounts::new();
    for line in passwd.lines() {
        let mut fields = line.split(':');
        if let (Some(name), Some(_), Some(uid)) = (fields.next(), fields.next(), fields.next()) {
            if let Ok(uid) = uid.parse::<u32>() {
                accounts.insert_user(name, uid);
            }
        }
    }
    for line in group.lines() {
        let mut fields = line.split(':');
        if let (Some(name), Some(_), Some(gid)) = (fields.next(), fields.next(), fields.next()) {
            if let Ok(gid) = gid.parse::<u32>() {
                accounts.insert_group(name, gid);
            }
        }
    }
    accounts
}

pub(crate) struct HostTime {
    version: String,
    debug_timestamp: String,
}

pub(crate) fn host_time() -> HostTime {
    format_host_time(Local::now().naive_local())
}

fn format_host_time(now: NaiveDateTime) -> HostTime {
    const WEEKDAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let weekday = WEEKDAYS[now.weekday().num_days_from_monday() as usize];
    let month = MONTHS[now.month0() as usize];
    HostTime {
        version: format!(
            "{weekday} {month} {:>2} {:02}:{:02}:{:02} {}",
            now.day(),
            now.hour(),
            now.minute(),
            now.second(),
            now.year()
        ),
        debug_timestamp: format!(
            "{:04}/{:02}/{:02}-{:02}:{:02}:{:02}",
            now.year(),
            now.month(),
            now.day(),
            now.hour(),
            now.minute(),
            now.second()
        ),
    }
}

pub(crate) enum Diagnostics {
    Stderr,
    File(fs::File),
}

impl Diagnostics {
    fn write_line(&mut self, message: &str) -> io::Result<()> {
        match self {
            Self::Stderr => {
                let mut stderr = io::stderr().lock();
                stderr.write_all(message.as_bytes())?;
                stderr.write_all(b"\n")?;
                stderr.flush()
            }
            Self::File(file) => {
                file.write_all(message.as_bytes())?;
                file.write_all(b"\n")?;
                file.flush()
            }
        }
    }
}

fn effective_logfile(options: &CliOptions) -> &str {
    match options.daemon.logfile.as_deref() {
        Some(path) if !path.is_empty() => path,
        _ => "/dev/null",
    }
}

pub(crate) fn prepare_diagnostics(options: &CliOptions) -> Result<Diagnostics, CommandError> {
    let logfile = effective_logfile(options);
    if options.daemon.keeplogfile == 0 && logfile != "/dev/null" && Path::new(logfile).is_file() {
        let _ = fs::remove_file(logfile);
    }
    if options.background || logfile == "/dev/null" {
        return Ok(Diagnostics::Stderr);
    }
    let file = fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(logfile)
        .map_err(|error| CommandError::LogFile {
            path: logfile.to_string(),
            error,
        })?;
    Ok(Diagnostics::File(file))
}

fn emit_debug(
    options: &CliOptions,
    timestamp: &str,
    diagnostics: &mut Diagnostics,
) -> io::Result<()> {
    if options.verbosity >= 2 {
        diagnostics.write_line(&format!("[{timestamp}]     Configuration::Load"))?;
    }
    if options.verbosity >= 3 {
        for path in cli::configuration_paths(options) {
            diagnostics.write_line(&format!("Loading file: {}", path.display()))?;
        }
    }
    Ok(())
}

fn effective_loglevel(tree: &Tree, cli_verbosity: usize) -> String {
    if cli_verbosity > 0 {
        return cli_verbosity.to_string();
    }
    let root = tree.root();
    tree.map_get(root, "daemon")
        .and_then(|daemon| tree.map_get(daemon, "loglevel"))
        .and_then(|value| tree.scalar_text(value))
        .unwrap_or("0")
        .to_string()
}

pub(crate) fn report(diagnostics: &mut Diagnostics, message: &str) {
    if diagnostics.write_line(message).is_err() {
        eprintln!("{message}");
    }
}

pub(crate) fn run_show(
    options: &CliOptions,
    host_time: HostTime,
    diagnostics: &mut Diagnostics,
) -> Result<(), CommandError> {
    emit_debug(options, &host_time.debug_timestamp, diagnostics).map_err(CommandError::Output)?;

    let tree = load_configuration(options)?;
    let context = ResolveContext {
        version: host_time.version,
        accounts: host_accounts(),
    };
    let resolved = loader::resolve(tree, &context, &config_registry());
    let loglevel = effective_loglevel(&resolved, options.verbosity);
    let output = dumper::render(&resolved)?;

    {
        let mut stdout = io::stdout().lock();
        stdout
            .write_all(output.as_bytes())
            .map_err(CommandError::Output)?;
        stdout.flush().map_err(CommandError::Output)?;
    }
    diagnostics
        .write_line(&format!("loglevel = {loglevel}"))
        .map_err(CommandError::Output)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::DaemonOverrides;
    use tempfile::TempDir;

    #[test]
    fn formats_host_time_like_perl_localtime() {
        let now = NaiveDateTime::new(
            chrono::NaiveDate::from_ymd_opt(2026, 1, 5).expect("valid date"),
            chrono::NaiveTime::from_hms_opt(3, 4, 5).expect("valid time"),
        );

        let host_time = format_host_time(now);

        assert_eq!(host_time.version, "Mon Jan  5 03:04:05 2026");
        assert_eq!(host_time.debug_timestamp, "2026/01/05-03:04:05");

        let year_end = NaiveDateTime::new(
            chrono::NaiveDate::from_ymd_opt(2026, 12, 26).expect("valid date"),
            chrono::NaiveTime::from_hms_opt(11, 22, 50).expect("valid time"),
        );

        let host_time = format_host_time(year_end);

        assert_eq!(host_time.version, "Sat Dec 26 11:22:50 2026");
        assert_eq!(host_time.debug_timestamp, "2026/12/26-11:22:50");
    }

    #[test]
    fn show_renders_loaded_tree_with_cli_overrides_and_locale_version() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let config = fixture.path().join("show.conf");
        fs::write(
            &config,
            "dynamic.1.name=load\ndynamic.1.interval=2\ndynamic.2.name=memory\ndynamic.2.interval=3\n",
        )
        .expect("write configuration fixture");
        let options = CliOptions {
            config_files: vec![config.to_string_lossy().into_owned()],
            daemon: DaemonOverrides {
                addr: Some("127.0.0.1".to_string()),
                readonly: 1,
                ..DaemonOverrides::default()
            },
            background: false,
            show: true,
            verbosity: 0,
            help: false,
            version: false,
        };

        let tree = load_configuration(&options).expect("load configuration");
        let context = ResolveContext::new("test-version");
        let resolved = loader::resolve(tree, &context, &config_registry());
        let output = dumper::render(&resolved).expect("render configuration");
        let value: serde_json::Value =
            serde_json::from_str(&output).expect("show output should be valid JSON");

        assert_eq!(value["version"].as_str(), Some("test-version"));
        assert_eq!(value["show"].as_str(), Some("1"));
        assert_eq!(value["daemon"]["addr"].as_str(), Some("127.0.0.1"));
        assert_eq!(value["daemon"]["readonly"].as_str(), Some("1"));
        assert!(value["rrd"].is_null());
        assert_eq!(value["maxinterval"].as_str(), Some("6"));
        assert_eq!(value["dynamic"][0]["name"].as_str(), Some("load"));
    }

    #[test]
    fn missing_primary_configuration_returns_legacy_open_error() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let missing = fixture.path().join("missing.conf");
        let options = CliOptions {
            config_files: vec![missing.to_string_lossy().into_owned()],
            show: true,
            ..CliOptions::default()
        };

        let error = load_configuration(&options).expect_err("missing file should fail");
        let message = error.to_string();
        assert!(message.contains("Error while openning configuration file"));
        assert!(message.contains(&missing.display().to_string()));
    }

    #[test]
    fn parses_host_account_sources() {
        let accounts = accounts_from_sources(
            "root:x:0:0:root:/root:/bin/bash\npi:x:1001:1001::/home/pi:/bin/sh\n",
            "root:x:0:\npi:x:1001:\n",
        );

        assert_eq!(accounts.uid("root"), Some(0));
        assert_eq!(accounts.uid("pi"), Some(1001));
        assert_eq!(accounts.gid("root"), Some(0));
        assert_eq!(accounts.gid("pi"), Some(1001));
        assert_eq!(accounts.uid("unknown"), None);
    }

    #[test]
    fn logfile_is_truncated_unless_keep_is_requested() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let logfile = fixture.path().join("rpimonitor.log");
        fs::write(&logfile, "old content\n").expect("write existing log");

        let mut options = CliOptions {
            daemon: DaemonOverrides {
                logfile: Some(logfile.to_string_lossy().into_owned()),
                ..DaemonOverrides::default()
            },
            ..CliOptions::default()
        };
        let mut diagnostics = prepare_diagnostics(&options).expect("open truncated log");
        diagnostics.write_line("new content").expect("write log");
        drop(diagnostics);
        let content = fs::read_to_string(&logfile).expect("read log");
        assert!(!content.contains("old content"));
        assert!(content.contains("new content"));

        options.daemon.keeplogfile = 1;
        let mut diagnostics = prepare_diagnostics(&options).expect("open appended log");
        diagnostics.write_line("more content").expect("append log");
        drop(diagnostics);
        let content = fs::read_to_string(&logfile).expect("read appended log");
        assert!(content.contains("new content"));
        assert!(content.contains("more content"));
    }

    #[test]
    fn effective_loglevel_prefers_cli_verbosity_then_configuration() {
        let fixture = TempDir::new().expect("create test fixture directory");
        let config = fixture.path().join("loglevel.conf");
        fs::write(&config, "daemon.loglevel=2\n").expect("write configuration fixture");
        let options = CliOptions {
            config_files: vec![config.to_string_lossy().into_owned()],
            show: true,
            ..CliOptions::default()
        };

        let tree = load_configuration(&options).expect("load configuration");
        let resolved = loader::resolve(
            tree,
            &ResolveContext::new("test-version"),
            &config_registry(),
        );
        assert_eq!(effective_loglevel(&resolved, 0), "2");
        assert_eq!(effective_loglevel(&resolved, 3), "3");
    }
}
