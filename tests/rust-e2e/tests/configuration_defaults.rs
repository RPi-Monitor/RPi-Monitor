use std::ffi::OsString;

use rpimonitor_e2e::{parse_configuration_dump, run, write_config, TempDir};
use serde_json::Value;

fn show_configuration(config_contents: &str) -> Value {
    let directory = TempDir::new().expect("create temporary test directory");
    let config = write_config(directory.path(), "daemon.conf", config_contents);
    let output = run(
        &[
            OsString::from("-c"),
            config.into_os_string(),
            OsString::from("-r"),
            OsString::from("-s"),
        ],
        directory.path(),
    );
    assert!(
        matches!(output.status.code(), Some(0)),
        "show mode exited unexpectedly: {:?}; stderr={}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr),
    );
    parse_configuration_dump(&output.stdout)
}

#[test]
fn readonly_show_mode_exposes_documented_daemon_defaults() {
    let output = show_configuration("");
    for (key, expected) in [
        ("user", "pi"),
        ("group", "pi"),
        ("noserver", "0"),
        ("port", "8888"),
        ("addr", "0.0.0.0"),
        ("delay", "10"),
        ("defaultinterval", "1"),
        ("readonly", "1"),
        ("timeout", "5"),
        ("sharedmemkey", "20130906"),
    ] {
        assert_eq!(
            output["daemon"][key].as_str(),
            Some(expected),
            "missing default {key:?} in {output}"
        );
    }
}

#[test]
fn explicit_daemon_settings_override_defaults() {
    let output = show_configuration(
        "daemon.port=9999\ndaemon.addr=127.0.0.1\ndaemon.delay=3\ndaemon.timeout=15\n",
    );
    for (key, expected) in [
        ("port", "9999"),
        ("addr", "127.0.0.1"),
        ("delay", "3"),
        ("timeout", "15"),
    ] {
        assert_eq!(
            output["daemon"][key].as_str(),
            Some(expected),
            "missing override {key:?} in {output}"
        );
    }
}

#[test]
fn missing_configuration_file_reports_the_open_error() {
    let directory = TempDir::new().expect("create temporary test directory");
    let missing_config = directory.path().join("does-not-exist.conf");
    let output = run(
        &[
            OsString::from("-c"),
            missing_config.clone().into_os_string(),
            OsString::from("-r"),
            OsString::from("-s"),
        ],
        directory.path(),
    );

    assert!(
        !output.status.success(),
        "a missing configuration file must fail; stdout={:?}; stderr={:?}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8(output.stderr).expect("stderr should be UTF-8");
    assert!(
        stderr.contains("Error while openning configuration file")
            && stderr.contains(&missing_config.display().to_string()),
        "missing configuration should report the attempted path; stderr={stderr:?}"
    );
}
