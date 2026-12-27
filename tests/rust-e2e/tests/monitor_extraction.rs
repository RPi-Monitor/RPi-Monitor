use std::ffi::OsString;

use rpimonitor_e2e::{parse_configuration_dump, run, write_config, TempDir};
use serde_json::Value;

fn show_dynamic_configuration(
    source: &str,
    regexp: &str,
    postprocess: &str,
    default: &str,
    name: &str,
) -> Value {
    let directory = TempDir::new().expect("create temporary test directory");
    let config = write_config(
        directory.path(),
        "extraction.conf",
        &format!(
            "dynamic.1.name={name}\ndynamic.1.source={source}\ndynamic.1.regexp={regexp}\ndynamic.1.postprocess={postprocess}\ndynamic.1.default={default}\n"
        ),
    );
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
        "rpimonitord --show failed: {:?}\nstdout:\n{}\nstderr:\n{}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr),
    );
    parse_configuration_dump(&output.stdout)
}

#[test]
fn multiple_capture_groups_and_postprocessing_rules_are_loaded() {
    let output = show_dynamic_configuration(
        "/tmp/extraction-source.txt",
        r"(\d+)\s+(\d+)",
        "$1*2,$2+3",
        "0,0",
        "first,second",
    );

    let entry = &output["dynamic"][0];
    assert_eq!(entry["source"].as_str(), Some("/tmp/extraction-source.txt"));
    assert_eq!(entry["regexp"].as_str(), Some(r"(\d+)\s+(\d+)"));
    assert_eq!(entry["postprocess"].as_str(), Some("$1*2,$2+3"));
    assert_eq!(entry["default"].as_str(), Some("0,0"));
    assert_eq!(entry["name"].as_str(), Some("first,second"));
}

#[test]
fn matching_expression_and_default_are_kept_in_the_loaded_configuration() {
    let output = show_dynamic_configuration(
        "/tmp/extraction-source.txt",
        r"value=(\d+)",
        "",
        "-1",
        "value",
    );

    let entry = &output["dynamic"][0];
    assert_eq!(entry["regexp"].as_str(), Some(r"value=(\d+)"));
    assert_eq!(entry["default"].as_str(), Some("-1"));
}

#[test]
fn arithmetic_postprocessing_expression_is_loaded_without_modification() {
    let output = show_dynamic_configuration(
        "/tmp/extraction-source.txt",
        r"(\d+)\s+(\d+)",
        "$1*100,$2/3",
        "0,0",
        "scaled,third",
    );

    assert_eq!(
        output["dynamic"][0]["postprocess"].as_str(),
        Some("$1*100,$2/3")
    );
}
