use std::ffi::OsString;

use rpimonitor_e2e::{parse_configuration_dump, run, write_config, TempDir};
use serde_json::{json, Value};

fn show_configuration(directory: &TempDir, files: &[&str]) -> Value {
    let mut args = Vec::new();
    for file in files {
        args.push(OsString::from("-c"));
        args.push(OsString::from(file));
    }
    args.extend([OsString::from("-r"), OsString::from("-s")]);

    let output = run(&args, directory.path());
    assert!(
        matches!(output.status.code(), Some(0)),
        "rpimonitord --show exited unexpectedly: {:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    parse_configuration_dump(&output.stdout)
}

fn dynamic_names(dump: &Value) -> Vec<&str> {
    dump["dynamic"]
        .as_array()
        .expect("dynamic entries should be an array")
        .iter()
        .filter_map(|entry| entry["name"].as_str())
        .collect()
}

#[test]
fn dotted_keys_sharing_an_index_are_grouped_into_one_entry() {
    let directory = TempDir::new().expect("create temporary test directory");
    let config = write_config(
        directory.path(),
        "shared.conf",
        "dynamic.1.name=load\ndynamic.1.source=/proc/loadavg\n",
    );

    let output = show_configuration(&directory, &[config.to_str().expect("UTF-8 config path")]);

    let entries = output["dynamic"]
        .as_array()
        .expect("dynamic entries should be an array");
    assert_eq!(
        entries.len(),
        1,
        "same index should produce one entry: {output}"
    );
    assert_eq!(entries[0]["name"].as_str(), Some("load"));
    assert_eq!(entries[0]["source"].as_str(), Some("/proc/loadavg"));
}

#[test]
fn reusing_an_index_in_a_second_file_appends_instead_of_overwriting() {
    let directory = TempDir::new().expect("create temporary test directory");
    let first = write_config(directory.path(), "first.conf", "dynamic.1.name=first\n");
    let second = write_config(directory.path(), "second.conf", "dynamic.1.name=second\n");

    let output = show_configuration(
        &directory,
        &[
            first.to_str().expect("UTF-8 first config path"),
            second.to_str().expect("UTF-8 second config path"),
        ],
    );

    assert_eq!(dynamic_names(&output), ["first", "second"]);
}

#[test]
fn indexed_configuration_entries_are_kept_in_order() {
    let directory = TempDir::new().expect("create temporary test directory");
    let config = write_config(
        directory.path(),
        "arrays.conf",
        "web.status.1.title=First Status\nweb.status.2.title=Second Status\nweb.status.3.title=Third Status\ndynamic.1.name=cpu_usage\ndynamic.2.name=memory_usage\ndynamic.3.name=disk_usage\n",
    );

    let output = show_configuration(&directory, &[config.to_str().expect("UTF-8 config path")]);

    let titles: Vec<&str> = output["web"]["status"]
        .as_array()
        .expect("status entries should be an array")
        .iter()
        .filter_map(|entry| entry["title"].as_str())
        .collect();
    assert_eq!(
        titles,
        ["First Status", "Second Status", "Third Status"],
        "indexed status entries are out of order: {output}"
    );
    assert_eq!(
        dynamic_names(&output),
        ["cpu_usage", "memory_usage", "disk_usage"]
    );
}

#[test]
fn menu_uses_default_labels_when_status_and_statistics_titles_are_missing() {
    let directory = TempDir::new().expect("create temporary test directory");
    let config = write_config(
        directory.path(),
        "menu-defaults.conf",
        "web.status.1.content=Status details\nweb.statistics.1.content=Statistics details\n",
    );

    let output = show_configuration(&directory, &[config.to_str().expect("UTF-8 config path")]);

    assert_eq!(
        output["web"]["menu"]["status"],
        json!(["Status"]),
        "status entry without a title should use the default menu label: {output}"
    );
    assert_eq!(
        output["web"]["menu"]["statistics"],
        json!(["Statistics"]),
        "statistics entry without a title should use the default menu label: {output}"
    );
}

#[test]
fn nested_indexed_status_content_is_preserved_in_order() {
    let directory = TempDir::new().expect("create temporary test directory");
    let config = write_config(
        directory.path(),
        "nested-content.conf",
        "web.status.1.title=System Status\nweb.status.1.content.1=First detail\nweb.status.1.content.2=Second detail\n",
    );

    let output = show_configuration(&directory, &[config.to_str().expect("UTF-8 config path")]);

    assert_eq!(
        output["web"]["status"][0]["title"].as_str(),
        Some("System Status")
    );
    assert_eq!(
        output["web"]["status"][0]["content"],
        json!(["First detail", "Second detail"]),
        "indexed status content should retain its configured order: {output}"
    );
}

#[test]
fn nested_numeric_configuration_keys_build_nested_arrays() {
    let directory = TempDir::new().expect("create temporary test directory");
    let config = write_config(
        directory.path(),
        "nested-arrays.conf",
        "web.status.1.content.1.1=First detail\nweb.status.1.content.1.2=Second detail\n",
    );

    let output = show_configuration(&directory, &[config.to_str().expect("UTF-8 config path")]);

    assert_eq!(
        output["web"]["status"][0]["content"],
        json!([["First detail", "Second detail"]]),
        "nested numeric keys should preserve array order: {output}"
    );
}

#[test]
fn dynamic_rrd_declarations_are_preserved_in_loaded_configuration() {
    let directory = TempDir::new().expect("create temporary test directory");
    let config = write_config(
        directory.path(),
        "rrd.conf",
        "dynamic.1.name=cpu_usage\ndynamic.1.source=/proc/loadavg\ndynamic.1.rrd=GAUGE\ndynamic.2.name=memory_usage\ndynamic.2.source=/proc/meminfo\ndynamic.2.rrd=COUNTER\n",
    );

    let output = show_configuration(&directory, &[config.to_str().expect("UTF-8 config path")]);

    assert_eq!(
        output["dynamic"][0]["rrd"].as_str(),
        Some("GAUGE"),
        "GAUGE declaration missing from loaded configuration: {output}"
    );
    assert_eq!(
        output["dynamic"][1]["rrd"].as_str(),
        Some("COUNTER"),
        "COUNTER declaration missing from loaded configuration: {output}"
    );
    assert_eq!(
        output["rrd"].as_array().map(Vec::len),
        Some(2),
        "RRD entries should expand to a two-entry array: {output}"
    );
    assert_eq!(
        output["rrd"][0], output["dynamic"][0],
        "first RRD entry should expand to the first dynamic entry: {output}"
    );
    assert_eq!(
        output["rrd"][1], output["dynamic"][1],
        "second RRD entry should expand to the second dynamic entry: {output}"
    );
}

#[test]
fn missing_configuration_file_reports_an_error() {
    let directory = TempDir::new().expect("create temporary test directory");
    let missing = directory.path().join("missing.conf");
    let output = run(
        &[OsString::from("-c"), missing.clone().into_os_string()],
        directory.path(),
    );

    assert_ne!(
        output.status.code(),
        Some(0),
        "missing configuration should fail; stdout={:?}; stderr={:?}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        stderr.contains("Error while openning configuration file")
            && stderr.contains(&missing.display().to_string()),
        "expected a missing-configuration diagnostic for {}; stderr={stderr:?}",
        missing.display()
    );
}

#[test]
fn addon_without_title_is_omitted_from_the_menu() {
    let directory = TempDir::new().expect("create temporary test directory");
    let config = write_config(
        directory.path(),
        "addon-without-title.conf",
        "web.status.1.content=Status body\nweb.addons.1.content=Addon body\n",
    );

    let output = show_configuration(&directory, &[config.to_str().expect("UTF-8 config path")]);

    assert_eq!(
        output["web"]["addons"][0]["content"].as_str(),
        Some("Addon body"),
        "configured add-on content should be loaded: {output}"
    );
    let menu = output["web"]["menu"]
        .as_object()
        .expect("menu should be generated");
    assert!(
        !menu.contains_key("addons"),
        "an add-on without a title should not be listed in the menu: {menu:?}"
    );
}

#[test]
fn nested_status_fields_and_dynamic_regex_are_preserved() {
    let directory = TempDir::new().expect("create temporary test directory");
    let config = write_config(
        directory.path(),
        "nested.conf",
        "web.status.1.title=System Status\nweb.status.1.content=CPU: %cpu.0.percent%%\nweb.status.2.title=Network Status\nweb.status.2.content=IP: %network.0.ip%\ndynamic.1.name=cpu_usage\ndynamic.1.source=cat /proc/loadavg\ndynamic.1.regexp=(\\S+)\\s+(\\S+)\\s+(\\S+)\n",
    );

    let output = show_configuration(&directory, &[config.to_str().expect("UTF-8 config path")]);

    assert_eq!(
        output["web"]["status"][0]["title"].as_str(),
        Some("System Status")
    );
    assert_eq!(
        output["web"]["status"][0]["content"].as_str(),
        Some("CPU: %cpu.0.percent%%")
    );
    assert_eq!(
        output["web"]["status"][1]["title"].as_str(),
        Some("Network Status")
    );
    assert_eq!(
        output["web"]["status"][1]["content"].as_str(),
        Some("IP: %network.0.ip%")
    );
    assert_eq!(output["dynamic"][0]["name"].as_str(), Some("cpu_usage"));
    assert_eq!(
        output["dynamic"][0]["source"].as_str(),
        Some("cat /proc/loadavg")
    );
    assert_eq!(
        output["dynamic"][0]["regexp"].as_str(),
        Some(r"(\S+)\s+(\S+)\s+(\S+)")
    );
}

#[test]
fn equals_signs_inside_values_are_not_treated_as_key_separators() {
    let directory = TempDir::new().expect("create temporary test directory");
    let config = write_config(
        directory.path(),
        "equals-value.conf",
        "dynamic.1.name=conditional\ndynamic.1.source=printf 0\ndynamic.1.postprocess=$1==0?1:2\nweb.page.pagetitle=Monitor=Status\n",
    );

    let output = show_configuration(&directory, &[config.to_str().expect("UTF-8 config path")]);

    assert_eq!(output["dynamic"][0]["name"].as_str(), Some("conditional"));
    assert_eq!(
        output["dynamic"][0]["postprocess"].as_str(),
        Some("$1==0?1:2")
    );
    assert_eq!(
        output["web"]["page"]["pagetitle"].as_str(),
        Some("Monitor=Status")
    );
}

#[test]
fn dynamic_intervals_set_maxinterval_and_missing_intervals_use_default() {
    let directory = TempDir::new().expect("create temporary test directory");
    let config = write_config(
        directory.path(),
        "intervals.conf",
        "daemon.defaultinterval=4\ndynamic.1.name=two_seconds\ndynamic.1.source=/bin/echo 2\ndynamic.1.regexp=(\\d+)\ndynamic.1.interval=2\ndynamic.2.name=three_seconds\ndynamic.2.source=/bin/echo 3\ndynamic.2.regexp=(\\d+)\ndynamic.2.interval=3\ndynamic.3.name=default_interval\ndynamic.3.source=/bin/echo 4\ndynamic.3.regexp=(\\d+)\n",
    );

    let output = show_configuration(&directory, &[config.to_str().expect("UTF-8 config path")]);

    assert_eq!(
        output["maxinterval"].as_str(),
        Some("6"),
        "intervals 2 and 3 should produce maxinterval 6; dump: {output}"
    );
    let intervals: Vec<(&str, &str)> = output["dynamic"]
        .as_array()
        .expect("dynamic entries should be an array")
        .iter()
        .map(|entry| {
            (
                entry["name"].as_str().expect("dynamic entry name"),
                entry["interval"].as_str().expect("resolved interval"),
            )
        })
        .collect();
    assert_eq!(
        intervals,
        [
            ("two_seconds", "2"),
            ("three_seconds", "3"),
            ("default_interval", "4")
        ],
        "missing interval should inherit defaultinterval=4; dump: {output}"
    );
}

#[test]
fn include_directive_loads_additional_configuration_file() {
    let directory = TempDir::new().expect("create temporary test directory");
    write_config(
        directory.path(),
        "included.conf",
        "daemon.port=9001\ndynamic.1.name=included_metric\ndynamic.1.source=/bin/echo 5\ndynamic.1.regexp=(\\\\d+)\n",
    );
    let main = write_config(
        directory.path(),
        "main.conf",
        "include=included.conf\ndaemon.port=9002\ndynamic.1.name=main_metric\n",
    );

    let output = show_configuration(
        &directory,
        &[main.to_str().expect("UTF-8 main config path")],
    );

    assert_eq!(
        output["daemon"]["port"].as_str(),
        Some("9001"),
        "included configuration's scalar value should be retained: {output}"
    );
    let names = dynamic_names(&output);
    assert!(
        names.contains(&"main_metric"),
        "main configuration's dynamic entry should be loaded: {output}"
    );
    assert!(
        names.contains(&"included_metric"),
        "included configuration's dynamic entry should also be loaded: {output}"
    );
}
