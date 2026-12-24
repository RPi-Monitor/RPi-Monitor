#![forbid(unsafe_code)]

const VERSION: &str = "{DEVELOPMENT}";

// Temporary exception approved for this PR until configuration loading is
// wired into the binary in #480.
#[allow(dead_code)]
mod config;

fn help() {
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
  -s, --show        Show configuration as loaded and exit
  -t, --timeout     KPI read timeout in seconds (Default: 5)
  -v, --verbose     Defines log level
  -V, --Version     Show version and exit

RAW DATA ACCESS
  Once RPi-Monitor is started the data representing the current status
  are available in json format and can be downloaded from the root of
  the web interface (ex: http://RpiAddress:8888/static.json)
    static.json:    Static information extracted at startup
    dynamic.json:   Current values of dynamic information extracted
    menu.json:      Description of menus when multiple pages are configured
"#
    );
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();

    if args
        .iter()
        .any(|arg| matches!(arg.as_str(), "-h" | "--help" | "-help"))
    {
        help();
        return;
    }

    if args
        .iter()
        .any(|arg| matches!(arg.as_str(), "-V" | "--Version" | "-Version"))
    {
        let executable =
            std::env::current_exe().unwrap_or_else(|_| std::path::PathBuf::from("rpimonitord"));
        eprintln!("{} version {}", executable.display(), VERSION);
        return;
    }

    eprintln!("rpimonitord: no Rust implementation for this option yet");
}
