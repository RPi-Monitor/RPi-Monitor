use std::ffi::OsString;

use rpimonitor_e2e::{parse_configuration_dump, run, write_config, TempDir};

#[test]
fn show_keeps_owner_defaults_derived_fields_and_array_order() {
    let directory = TempDir::new().expect("create temporary test directory");
    let config = write_config(
        directory.path(),
        "daemon.conf",
        r#"static.1.name=uptime
static.1.source=cat /proc/uptime
static.1.regexp=(\S+)
static.1.rrd=COUNTER
dynamic.1.name=cpu
dynamic.1.source=cat /proc/loadavg
dynamic.1.regexp=(\S+)
dynamic.1.interval=2
dynamic.2.name=memory
dynamic.2.source=cat /proc/meminfo
dynamic.2.regexp=(.*)
dynamic.2.interval=3
dynamic.2.rrd=GAUGE
web.page.pagetitle=Custom
web.status.1.title=System
web.status.2.content=Body
web.statistics.1.title=History
web.addons.1.title=Extra
web.addons.1.content=Extra body
snmpagent.description=custom
"#,
    );
    let output = run(
        &[
            OsString::from("-c"),
            config.into_os_string(),
            OsString::from("-s"),
        ],
        directory.path(),
    );
    assert!(
        matches!(output.status.code(), Some(0)),
        "--show exited unexpectedly: {:?}; stderr={}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );

    let dump = parse_configuration_dump(&output.stdout);
    assert!(dump["version"].as_str().is_some());

    for (key, expected) in [
        ("user", "pi"),
        ("group", "pi"),
        ("addr", "0.0.0.0"),
        ("port", "8888"),
        ("noserver", "0"),
        ("readonly", "0"),
        ("delay", "10"),
        ("defaultinterval", "1"),
        ("timeout", "5"),
        ("loglevel", "0"),
        ("sharedmemkey", "20130906"),
        ("webroot", "/usr/share/rpimonitor/web"),
        ("datastore", "/var/lib/rpimonitor"),
        ("logfile", "/dev/null"),
    ] {
        assert_eq!(
            dump["daemon"][key].as_str(),
            Some(expected),
            "unexpected daemon.{key} in {dump}"
        );
    }

    assert_eq!(dump["daemon"]["defaultinterval"].as_str(), Some("1"));
    assert_eq!(dump["dynamic"][0]["interval"].as_str(), Some("2"));
    assert_eq!(dump["dynamic"][1]["interval"].as_str(), Some("3"));
    assert_eq!(dump["maxinterval"].as_str(), Some("6"));

    assert_eq!(dump["web"]["page"]["icon"].as_str(), Some("img/logo.png"));
    assert_eq!(
        dump["web"]["page"]["menutitle"].as_str(),
        Some("'RPi-Monitor  <sub>('+data.hostname+')</sub>'")
    );
    assert_eq!(dump["web"]["page"]["pagetitle"].as_str(), Some("Custom"));
    assert_eq!(
        dump["web"]["menu"]["status"],
        serde_json::json!(["System", "Status"])
    );
    assert_eq!(
        dump["web"]["menu"]["statistics"],
        serde_json::json!(["History"])
    );
    assert_eq!(dump["web"]["menu"]["addons"], serde_json::json!(["Extra"]));

    assert_eq!(dump["snmpagent"]["rootoid"].as_str(), Some(".1.3.6.1.4.1"));
    assert_eq!(dump["snmpagent"]["description"].as_str(), Some("custom"));

    let rrd_names: Vec<&str> = dump["rrd"]
        .as_array()
        .expect("rrd index should be an array")
        .iter()
        .map(|entry| entry["name"].as_str().expect("rrd entry name"))
        .collect();
    assert_eq!(rrd_names, vec!["uptime", "memory"]);
    assert_eq!(
        dump["rrd"].as_array().expect("rrd array")[0],
        dump["static"][0]
    );
    assert_eq!(
        dump["rrd"].as_array().expect("rrd array")[1],
        dump["dynamic"][1]
    );
}

#[test]
fn show_derives_uid_and_gid_with_fallback_for_missing_accounts() {
    let directory = TempDir::new().expect("create temporary test directory");
    let config = write_config(
        directory.path(),
        "daemon.conf",
        "daemon.user=missing-user-505\ndaemon.group=missing-group-505\n",
    );
    let output = run(
        &[
            OsString::from("-c"),
            config.into_os_string(),
            OsString::from("-s"),
        ],
        directory.path(),
    );
    assert!(
        matches!(output.status.code(), Some(0)),
        "--show exited unexpectedly: {:?}; stderr={}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );

    let dump = parse_configuration_dump(&output.stdout);
    assert_eq!(dump["daemon"]["user"].as_str(), Some("missing-user-505"));
    assert_eq!(dump["daemon"]["group"].as_str(), Some("missing-group-505"));
    assert_eq!(dump["daemon"]["uid"].as_str(), Some("1000"));
    assert_eq!(dump["daemon"]["gid"].as_str(), Some("1000"));
}
