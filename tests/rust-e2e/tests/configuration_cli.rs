use std::ffi::OsString;

use rpimonitor_e2e::{parse_configuration_dump, run, write_config, TempDir};
use serde_json::Value;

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

#[test]
fn comments_and_blank_lines_are_ignored_when_loading_configuration() {
    let directory = TempDir::new().expect("create temporary test directory");
    let config = write_config(
        directory.path(),
        "comments.conf",
        "# whole-line comment\n\ndynamic.1.name=load\n  # indented comment\n",
    );

    let output = show_configuration(&directory, &[config.to_str().expect("UTF-8 config path")]);

    assert_eq!(output["dynamic"][0]["name"].as_str(), Some("load"));
    let text = output.to_string();
    assert!(
        !text.contains("whole-line comment"),
        "comment leaked into config: {text}"
    );
}

#[test]
fn included_configuration_is_loaded_after_the_parent_file() {
    let directory = TempDir::new().expect("create temporary test directory");
    let child = write_config(directory.path(), "included.conf", "dynamic.1.name=child\n");
    let parent = write_config(
        directory.path(),
        "parent.conf",
        &format!("dynamic.1.name=parent\ninclude={}\n", child.display()),
    );

    let output = show_configuration(
        &directory,
        &[parent.to_str().expect("UTF-8 parent config path")],
    );

    let names: Vec<&str> = output["dynamic"]
        .as_array()
        .expect("dynamic entries should be an array")
        .iter()
        .filter_map(|entry| entry["name"].as_str())
        .collect();
    assert_eq!(names, ["parent", "child"]);
}

#[test]
fn missing_include_target_does_not_prevent_startup() {
    let directory = TempDir::new().expect("create temporary test directory");
    let parent = write_config(
        directory.path(),
        "parent.conf",
        "dynamic.1.name=parent\ninclude=does-not-exist.conf\n",
    );

    let output = show_configuration(
        &directory,
        &[parent.to_str().expect("UTF-8 parent config path")],
    );

    assert_eq!(output["dynamic"][0]["name"].as_str(), Some("parent"));
}

#[test]
fn combined_interval_is_visible_in_the_loaded_configuration() {
    let directory = TempDir::new().expect("create temporary test directory");
    let config = write_config(
        directory.path(),
        "intervals.conf",
        "dynamic.1.name=first\ndynamic.1.interval=2\ndynamic.2.name=second\ndynamic.2.interval=3\n",
    );

    let output = show_configuration(&directory, &[config.to_str().expect("UTF-8 config path")]);

    assert_eq!(
        output["maxinterval"].as_str(),
        Some("6"),
        "expected combined interval 6 for intervals 2 and 3: {output}"
    );
}

#[test]
fn nested_keys_and_values_containing_equals_are_preserved() {
    let directory = TempDir::new().expect("create temporary test directory");
    let config = write_config(
        directory.path(),
        "nested.conf",
        "web.page.title=Monitor\ndynamic.1.source=/proc/loadavg\ndynamic.1.name=load\ndynamic.1.postprocess=$1*2\n",
    );

    let output = show_configuration(&directory, &[config.to_str().expect("UTF-8 config path")]);

    assert_eq!(output["web"]["page"]["title"].as_str(), Some("Monitor"));
    assert_eq!(output["dynamic"][0]["name"].as_str(), Some("load"));
    assert_eq!(
        output["dynamic"][0]["source"].as_str(),
        Some("/proc/loadavg")
    );
    assert_eq!(output["dynamic"][0]["postprocess"].as_str(), Some("$1*2"));
}

#[test]
fn long_show_option_prints_configuration_dump_and_loglevel() {
    let directory = TempDir::new().expect("create temporary test directory");
    let config = write_config(directory.path(), "show.conf", "dynamic.1.name=load\n");

    let output = run(
        &[
            OsString::from("-c"),
            config.into_os_string(),
            OsString::from("--show"),
        ],
        directory.path(),
    );

    assert!(
        matches!(output.status.code(), Some(0)),
        "--show exited unexpectedly: {:?}; stdout={:?}; stderr={:?}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let dump = parse_configuration_dump(&output.stdout);
    assert_eq!(
        dump["dynamic"][0]["name"].as_str(),
        Some("load"),
        "--show did not print the loaded configuration: {dump}"
    );
    let stderr = String::from_utf8(output.stderr).expect("stderr should be UTF-8");
    assert!(
        stderr.contains("loglevel = 0"),
        "--show did not report the log level on stderr: {stderr:?}"
    );
}
