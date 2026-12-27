use std::ffi::OsString;
use std::path::{Path, PathBuf};

use rpimonitor_e2e::{
    parse_configuration_dump, repository_root, run_direct, write_config, TempDir,
};
use serde_json::Value;

const FIXTURES: &[(&str, &str)] = &[
    ("defaults", ""),
    (
        "configuration-features",
        r#"daemon.port=9999
daemon.addr=127.0.0.1
daemon.delay=3
daemon.timeout=15
daemon.defaultinterval=4
static.1.name=memory_total
static.1.source=cat /proc/meminfo
static.1.regexp=(.*)
static.1.rrd=GAUGE
dynamic.1.name=cpu_usage
dynamic.1.source=cat /proc/loadavg
dynamic.1.regexp=(\S+)\s+(\S+)\s+(\S+)
dynamic.1.postprocess=$1*2,$2+3
dynamic.1.default=0,0
dynamic.1.interval=2
dynamic.2.name=memory_usage
dynamic.2.source=cat /proc/meminfo
dynamic.2.regexp=(.*)
dynamic.2.interval=3
dynamic.2.rrd=COUNTER
web.page.pagetitle=Monitor=Status
web.status.1.title=System Status
web.status.1.content.1.1=First detail
web.status.1.content.1.2=Second detail
web.status.2.content=CPU: %cpu.0.percent%%
web.statistics.1.title=History
web.statistics.1.content=Stats body
web.addons.1.title=Addon
web.addons.1.content=Addon body
alert.high_temp.active=data.uptime>5
alert.high_temp.trigger=data.test_temperature>30
alert.high_temp.maxalertduration=10
alert.high_temp.cancelvalidation=5
alert.high_temp.resendperiod=30
"#,
    ),
];

fn perl_binary() -> PathBuf {
    repository_root().join("src/usr/bin/rpimonitord")
}

fn rust_binary() -> PathBuf {
    repository_root().join("target/debug/rpimonitord")
}

fn show_configuration(program: &Path, working_dir: &Path, config: &Path) -> Value {
    let output = run_direct(
        program,
        &[
            OsString::from("-c"),
            config.as_os_str().to_os_string(),
            OsString::from("-r"),
            OsString::from("-s"),
        ],
        working_dir,
    );
    assert!(
        matches!(output.status.code(), Some(0)),
        "{} --show failed: {:?}; stderr={}",
        program.display(),
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    parse_configuration_dump(&output.stdout)
}

fn normalize_volatile_fields(mut dump: Value) -> Value {
    if let Some(root) = dump.as_object_mut() {
        root.insert(
            "version".to_string(),
            Value::String("<normalized-version>".to_string()),
        );
    }
    dump
}

fn perl_reference_available(perl: &Path) -> bool {
    let directory = TempDir::new().expect("create temporary test directory");
    let output = run_direct(perl, &[OsString::from("-Version")], directory.path());
    if output.status.success() {
        return true;
    }
    let stderr = String::from_utf8_lossy(&output.stderr);
    if stderr.contains("IPC/ShareLite.pm") {
        eprintln!(
            "skipping configuration equivalence: Perl reference dependency IPC::ShareLite is missing"
        );
        return false;
    }
    panic!(
        "Perl reference failed to start: status={:?}; stderr={stderr}",
        output.status.code()
    );
}

fn assert_same_tree(perl: &Path, rust: &Path, directory: &TempDir, config: &Path, name: &str) {
    let perl_dump = show_configuration(perl, directory.path(), config);
    let rust_dump = show_configuration(rust, directory.path(), config);

    assert_eq!(
        normalize_volatile_fields(rust_dump),
        normalize_volatile_fields(perl_dump),
        "Perl and Rust loaded different configuration trees for fixture {name}"
    );
}

#[test]
fn perl_and_rust_load_the_same_configuration_tree() {
    let rust = rust_binary();
    assert!(
        rust.is_file(),
        "Rust binary not found at {}; build rpimonitord first",
        rust.display()
    );
    let perl = perl_binary();
    if !perl_reference_available(&perl) {
        return;
    }

    for (name, content) in FIXTURES {
        let directory = TempDir::new().expect("create temporary test directory");
        let config = write_config(directory.path(), "fixture.conf", content);
        assert_same_tree(&perl, &rust, &directory, &config, name);
    }
}

#[test]
fn perl_and_rust_load_the_same_included_configuration_tree() {
    let rust = rust_binary();
    assert!(
        rust.is_file(),
        "Rust binary not found at {}; build rpimonitord first",
        rust.display()
    );
    let perl = perl_binary();
    if !perl_reference_available(&perl) {
        return;
    }

    let directory = TempDir::new().expect("create temporary test directory");
    write_config(
        directory.path(),
        "included.conf",
        "daemon.port=9001\ndynamic.1.name=included_metric\ndynamic.1.source=/bin/echo 5\ndynamic.1.regexp=(\\d+)\n",
    );
    let main = write_config(
        directory.path(),
        "main.conf",
        "include=included.conf\ndaemon.port=9002\ndynamic.1.name=main_metric\n",
    );
    assert_same_tree(&perl, &rust, &directory, &main, "included-configuration");
}
