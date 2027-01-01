use std::ffi::OsString;
use std::fs;
use std::net::TcpListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, Instant};

use rpimonitor_e2e::{run, write_config, TempDir};

struct BackgroundDaemon {
    pid_file: PathBuf,
}

impl BackgroundDaemon {
    fn stop(&self) {
        let Ok(contents) = fs::read_to_string(&self.pid_file) else {
            return;
        };
        for pid in contents.split_whitespace() {
            let _ = Command::new("kill").args(["-TERM", pid]).status();
        }
    }

    fn stop_and_wait(&self, timeout: Duration) -> bool {
        self.stop_and_wait_with_signal("TERM", timeout)
    }

    fn interrupt_and_wait(&self, timeout: Duration) -> bool {
        self.stop_and_wait_with_signal("INT", timeout)
    }

    fn stop_and_wait_with_signal(&self, signal: &str, timeout: Duration) -> bool {
        let Ok(contents) = fs::read_to_string(&self.pid_file) else {
            return false;
        };
        let pids = contents.split_whitespace().collect::<Vec<_>>();
        if pids.is_empty() {
            return false;
        }
        let signal = format!("-{signal}");
        for pid in &pids {
            let _ = Command::new("kill").arg(&signal).arg(pid).status();
        }

        let deadline = Instant::now() + timeout;
        loop {
            let all_stopped = pids.iter().all(|pid| {
                let output = Command::new("ps").args(["-o", "stat=", "-p", pid]).output();
                match output {
                    Ok(output) => {
                        let state = String::from_utf8_lossy(&output.stdout);
                        state.trim().is_empty() || state.trim_start().starts_with('Z')
                    }
                    Err(_) => false,
                }
            });
            if all_stopped {
                let _ = fs::remove_file(&self.pid_file);
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

impl Drop for BackgroundDaemon {
    fn drop(&mut self) {
        self.stop();
    }
}

fn wait_for_file(path: &Path, timeout: Duration) -> bool {
    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline {
        if path.is_file() {
            return true;
        }
        thread::sleep(Duration::from_millis(100));
    }
    path.is_file()
}

fn json_scalar(json: &str, key: &str) -> Option<String> {
    let key = format!("\"{key}\":");
    let rest = json.split_once(&key)?.1.trim_start();
    let value = rest.split([',', '}']).next()?.trim();
    Some(value.trim_matches('"').to_owned())
}

fn assert_json_scalar(json: &str, key: &str, expected: &str) {
    assert_eq!(
        json_scalar(json, key).as_deref(),
        Some(expected),
        "JSON field {key:?} should equal {expected:?}; JSON: {json}"
    );
}

#[test]
fn occupied_web_server_port_reports_startup_error() {
    let directory = TempDir::new().expect("create temporary test directory");
    let webroot = directory.path().join("web");
    let datastore = directory.path().join("data");
    fs::create_dir_all(&webroot).expect("create webroot");
    fs::create_dir_all(datastore.join("stat")).expect("create datastore stat directory");

    let listener = TcpListener::bind(("127.0.0.1", 0)).expect("reserve occupied loopback port");
    let port = listener
        .local_addr()
        .expect("read occupied loopback port")
        .port();

    let config = write_config(
        directory.path(),
        "occupied-port.conf",
        &format!(
            "daemon.addr=127.0.0.1\ndaemon.port={port}\ndaemon.noserver=0\ndaemon.readonly=0\ndaemon.delay=1\ndaemon.timeout=5\ndaemon.datastore={}\ndaemon.webroot={}\n",
            datastore.display(),
            webroot.display()
        ),
    );

    let output = run(
        &[OsString::from("-c"), config.into_os_string()],
        directory.path(),
    );
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(
        matches!(output.status.code(), Some(3 | 255)),
        "occupied server port should fail startup; status={:?}; stderr={stderr:?}",
        output.status.code()
    );
    assert!(
        stderr.contains("Web server not started"),
        "startup should report the bind failure; stderr={stderr:?}"
    );
}

#[test]
fn no_server_mode_writes_runtime_extracted_and_postprocessed_json() {
    let directory = TempDir::new().expect("create temporary test directory");
    let webroot = directory.path().join("web");
    let datastore = directory.path().join("data");
    fs::create_dir_all(&webroot).expect("create webroot");
    fs::create_dir_all(datastore.join("stat")).expect("create RRD stat directory");

    let config = write_config(
        directory.path(),
        "noserver-runtime.conf",
        &format!(
            "daemon.noserver=1\ndaemon.readonly=0\ndaemon.delay=1\ndaemon.timeout=5\ndaemon.datastore={}\ndaemon.webroot={}\ndynamic.1.source=/bin/echo 21\ndynamic.1.regexp=(\\d+)\ndynamic.1.name=processed_metric\ndynamic.1.postprocess=$1*2\ndynamic.1.default=0\ndynamic.1.interval=1\n",
            datastore.display(),
            webroot.display()
        ),
    );
    let pid_file = directory.path().join("rpimonitor.pid");
    let daemon = BackgroundDaemon {
        pid_file: pid_file.clone(),
    };

    let output = run(
        &[
            OsString::from("-c"),
            config.into_os_string(),
            OsString::from("-b"),
            pid_file.into_os_string(),
        ],
        directory.path(),
    );
    assert!(
        matches!(output.status.code(), Some(0)),
        "daemon launch failed: status={:?}; stdout={:?}; stderr={:?}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let dynamic_json = webroot.join("dynamic.json");
    assert!(
        wait_for_file(&dynamic_json, Duration::from_secs(8)),
        "dynamic.json was not created; launch stderr={:?}",
        String::from_utf8_lossy(&output.stderr)
    );

    let data = fs::read_to_string(&dynamic_json).expect("read generated dynamic.json");
    assert_json_scalar(&data, "processed_metric", "42");

    assert!(
        daemon.stop_and_wait(Duration::from_secs(5)),
        "daemon processes did not stop after SIGTERM"
    );
}

#[test]
fn runtime_extraction_handles_multiple_capture_groups_and_postprocessing() {
    let directory = TempDir::new().expect("create temporary test directory");
    let webroot = directory.path().join("web");
    let datastore = directory.path().join("data");
    fs::create_dir_all(&webroot).expect("create webroot");
    fs::create_dir_all(datastore.join("stat")).expect("create RRD stat directory");

    let config = write_config(
        directory.path(),
        "noserver-multiple-groups.conf",
        &format!(
            "daemon.noserver=1\ndaemon.readonly=0\ndaemon.delay=1\ndaemon.timeout=5\ndaemon.datastore={}\ndaemon.webroot={}\ndynamic.1.source=/bin/echo 21 9\ndynamic.1.regexp=(\\d+)\\s+(\\d+)\ndynamic.1.name=first_metric,second_metric\ndynamic.1.postprocess=$1*2,$1+3\ndynamic.1.default=0,0\ndynamic.1.interval=1\n",
            datastore.display(),
            webroot.display()
        ),
    );
    let pid_file = directory.path().join("rpimonitor-multiple-groups.pid");
    let daemon = BackgroundDaemon {
        pid_file: pid_file.clone(),
    };
    let output = run(
        &[
            OsString::from("-c"),
            config.into_os_string(),
            OsString::from("-b"),
            pid_file.into_os_string(),
        ],
        directory.path(),
    );
    assert!(
        matches!(output.status.code(), Some(0)),
        "daemon launch failed: status={:?}; stdout={:?}; stderr={:?}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let dynamic_json = webroot.join("dynamic.json");
    assert!(
        wait_for_file(&dynamic_json, Duration::from_secs(8)),
        "dynamic.json was not created; launch stderr={:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data = fs::read_to_string(&dynamic_json).expect("read generated dynamic.json");
    assert_json_scalar(&data, "first_metric", "42");
    assert_json_scalar(&data, "second_metric", "12");
    assert!(
        daemon.stop_and_wait(Duration::from_secs(5)),
        "daemon processes did not stop after SIGTERM"
    );
}

#[test]
fn no_match_uses_configured_default_in_dynamic_json() {
    let directory = TempDir::new().expect("create temporary test directory");
    let webroot = directory.path().join("web");
    let datastore = directory.path().join("data");
    fs::create_dir_all(&webroot).expect("create webroot");
    fs::create_dir_all(datastore.join("stat")).expect("create RRD stat directory");

    let config = write_config(
        directory.path(),
        "noserver-no-match.conf",
        &format!(
            "daemon.noserver=1\ndaemon.readonly=0\ndaemon.delay=1\ndaemon.timeout=5\ndaemon.datastore={}\ndaemon.webroot={}\ndynamic.1.source=/bin/echo no-numeric-value\ndynamic.1.regexp=(\\d+)\ndynamic.1.name=fallback_metric\ndynamic.1.postprocess=$1*2\ndynamic.1.default=7\ndynamic.1.interval=1\n",
            datastore.display(),
            webroot.display()
        ),
    );
    let pid_file = directory.path().join("rpimonitor-no-match.pid");
    let daemon = BackgroundDaemon {
        pid_file: pid_file.clone(),
    };

    let output = run(
        &[
            OsString::from("-c"),
            config.into_os_string(),
            OsString::from("-b"),
            pid_file.into_os_string(),
        ],
        directory.path(),
    );
    assert!(
        matches!(output.status.code(), Some(0)),
        "daemon launch failed: status={:?}; stdout={:?}; stderr={:?}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let dynamic_json = webroot.join("dynamic.json");
    assert!(
        wait_for_file(&dynamic_json, Duration::from_secs(8)),
        "dynamic.json was not created; launch stderr={:?}",
        String::from_utf8_lossy(&output.stderr)
    );

    let data = fs::read_to_string(&dynamic_json).expect("read generated dynamic.json");
    assert_json_scalar(&data, "fallback_metric", "7");

    assert!(
        daemon.stop_and_wait(Duration::from_secs(5)),
        "daemon processes did not stop after SIGTERM"
    );
}

#[test]
fn runtime_command_expands_previously_extracted_data_values() {
    let directory = TempDir::new().expect("create temporary test directory");
    let webroot = directory.path().join("web");
    let datastore = directory.path().join("data");
    fs::create_dir_all(&webroot).expect("create webroot");
    fs::create_dir_all(datastore.join("stat")).expect("create RRD stat directory");

    let config = write_config(
        directory.path(),
        "noserver-data-expansion.conf",
        &format!(
            "daemon.noserver=1\ndaemon.readonly=0\ndaemon.delay=1\ndaemon.timeout=5\ndaemon.datastore={}\ndaemon.webroot={}\ndynamic.1.source=/bin/echo 23\ndynamic.1.regexp=(\\d+)\ndynamic.1.name=base_metric\ndynamic.1.default=0\ndynamic.1.interval=1\ndynamic.2.source=/bin/echo data.base_metric\ndynamic.2.regexp=(\\d+)\ndynamic.2.name=expanded_metric\ndynamic.2.default=0\ndynamic.2.interval=1\n",
            datastore.display(),
            webroot.display()
        ),
    );
    let pid_file = directory.path().join("rpimonitor-data-expansion.pid");
    let daemon = BackgroundDaemon {
        pid_file: pid_file.clone(),
    };
    let output = run(
        &[
            OsString::from("-c"),
            config.into_os_string(),
            OsString::from("-b"),
            pid_file.into_os_string(),
        ],
        directory.path(),
    );
    assert!(
        matches!(output.status.code(), Some(0)),
        "daemon launch failed: status={:?}; stdout={:?}; stderr={:?}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let dynamic_json = webroot.join("dynamic.json");
    assert!(
        wait_for_file(&dynamic_json, Duration::from_secs(8)),
        "dynamic.json was not created; launch stderr={:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data = fs::read_to_string(&dynamic_json).expect("read generated dynamic.json");
    assert_json_scalar(&data, "base_metric", "23");
    assert_json_scalar(&data, "expanded_metric", "23");
    assert!(
        daemon.stop_and_wait(Duration::from_secs(5)),
        "daemon processes did not stop after SIGTERM"
    );
}

#[test]
fn no_server_mode_writes_static_values_extracted_at_startup() {
    let directory = TempDir::new().expect("create temporary test directory");
    let webroot = directory.path().join("web");
    let datastore = directory.path().join("data");
    fs::create_dir_all(&webroot).expect("create webroot");
    fs::create_dir_all(datastore.join("stat")).expect("create RRD stat directory");

    let config = write_config(
        directory.path(),
        "noserver-static.conf",
        &format!(
            "daemon.noserver=1\ndaemon.readonly=0\ndaemon.delay=1\ndaemon.timeout=5\ndaemon.datastore={}\ndaemon.webroot={}\nstatic.1.source=/bin/echo 17\nstatic.1.regexp=(\\d+)\nstatic.1.name=startup_metric\nstatic.1.postprocess=$1*3\nstatic.1.default=0\n",
            datastore.display(),
            webroot.display()
        ),
    );
    let pid_file = directory.path().join("rpimonitor-static.pid");
    let daemon = BackgroundDaemon {
        pid_file: pid_file.clone(),
    };
    let output = run(
        &[
            OsString::from("-c"),
            config.into_os_string(),
            OsString::from("-b"),
            pid_file.into_os_string(),
        ],
        directory.path(),
    );
    assert!(
        matches!(output.status.code(), Some(0)),
        "daemon launch failed: status={:?}; stdout={:?}; stderr={:?}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let static_json = webroot.join("static.json");
    assert!(
        wait_for_file(&static_json, Duration::from_secs(8)),
        "static.json was not created; launch stderr={:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data = fs::read_to_string(&static_json).expect("read generated static.json");
    assert_json_scalar(&data, "startup_metric", "51");
    assert!(
        daemon.stop_and_wait(Duration::from_secs(5)),
        "daemon processes did not stop after SIGTERM"
    );
}

#[test]
fn no_server_mode_writes_configured_companion_json_files() {
    let directory = TempDir::new().expect("create temporary test directory");
    let webroot = directory.path().join("web");
    let datastore = directory.path().join("data");
    fs::create_dir_all(&webroot).expect("create webroot");
    fs::create_dir_all(datastore.join("stat")).expect("create RRD stat directory");

    let config = write_config(
        directory.path(),
        "noserver-companion-json.conf",
        &format!(
            "daemon.noserver=1\ndaemon.readonly=0\ndaemon.delay=1\ndaemon.timeout=5\ndaemon.datastore={}\ndaemon.webroot={}\nweb.status.1.title=System Status\nweb.status.1.content=Status body\nweb.statistics.1.title=Trend Statistics\nweb.addons.1.title=Test Addon\nweb.page.pagetitle=Test Dashboard\n",
            datastore.display(),
            webroot.display()
        ),
    );
    let pid_file = directory.path().join("rpimonitor-companion-json.pid");
    let daemon = BackgroundDaemon {
        pid_file: pid_file.clone(),
    };
    let output = run(
        &[
            OsString::from("-c"),
            config.into_os_string(),
            OsString::from("-b"),
            pid_file.into_os_string(),
        ],
        directory.path(),
    );
    assert!(
        matches!(output.status.code(), Some(0)),
        "daemon launch failed: status={:?}; stdout={:?}; stderr={:?}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let version_json = webroot.join("version.json");
    assert!(
        wait_for_file(&version_json, Duration::from_secs(8)),
        "version.json was not created; launch stderr={:?}",
        String::from_utf8_lossy(&output.stderr)
    );

    for filename in [
        "status.json",
        "page.json",
        "statistics.json",
        "friends.json",
        "menu.json",
        "addons.json",
        "version.json",
    ] {
        assert!(
            webroot.join(filename).is_file(),
            "expected no-server mode to create {filename}"
        );
    }

    let status = fs::read_to_string(webroot.join("status.json")).expect("read status.json");
    assert!(
        status.contains("System Status") && status.contains("Status body"),
        "status.json should contain configured status fields: {status}"
    );
    let page = fs::read_to_string(webroot.join("page.json")).expect("read page.json");
    assert!(
        page.contains("Test Dashboard"),
        "page.json should contain configured page title: {page}"
    );
    let statistics =
        fs::read_to_string(webroot.join("statistics.json")).expect("read statistics.json");
    assert!(
        statistics.contains("Trend Statistics"),
        "statistics.json should contain configured statistics: {statistics}"
    );
    let addons = fs::read_to_string(webroot.join("addons.json")).expect("read addons.json");
    assert!(
        addons.contains("Test Addon"),
        "addons.json should contain configured addon: {addons}"
    );
    let menu = fs::read_to_string(webroot.join("menu.json")).expect("read menu.json");
    assert!(
        menu.contains("System Status")
            && menu.contains("Trend Statistics")
            && menu.contains("Test Addon"),
        "menu.json should expose configured navigation entries: {menu}"
    );
    let version = fs::read_to_string(&version_json).expect("read version.json");
    assert!(
        json_scalar(&version, "version").is_some_and(|value| !value.is_empty()),
        "version.json should contain a non-empty version field: {version}"
    );

    assert!(
        daemon.stop_and_wait(Duration::from_secs(5)),
        "daemon processes did not stop after SIGTERM"
    );
}

#[test]
fn runtime_extraction_reads_flat_files_and_uses_last_matching_line() {
    let directory = TempDir::new().expect("create temporary test directory");
    let webroot = directory.path().join("web");
    let datastore = directory.path().join("data");
    fs::create_dir_all(&webroot).expect("create webroot");
    fs::create_dir_all(datastore.join("stat")).expect("create RRD stat directory");

    let source_file = directory.path().join("metric.txt");
    fs::write(
        &source_file,
        "no metric here\nvalue=11\nstill no metric\nvalue=29\n",
    )
    .expect("write flat-file source");

    let config = write_config(
        directory.path(),
        "noserver-flat-file.conf",
        &format!(
            "daemon.noserver=1\ndaemon.readonly=0\ndaemon.delay=1\ndaemon.timeout=5\ndaemon.datastore={}\ndaemon.webroot={}\ndynamic.1.source={}\ndynamic.1.regexp=value=(\\d+)\ndynamic.1.name=last_match\ndynamic.1.default=0\ndynamic.1.interval=1\n",
            datastore.display(),
            webroot.display(),
            source_file.display()
        ),
    );
    let pid_file = directory.path().join("rpimonitor-flat-file.pid");
    let daemon = BackgroundDaemon {
        pid_file: pid_file.clone(),
    };
    let output = run(
        &[
            OsString::from("-c"),
            config.into_os_string(),
            OsString::from("-b"),
            pid_file.into_os_string(),
        ],
        directory.path(),
    );
    assert!(
        matches!(output.status.code(), Some(0)),
        "daemon launch failed: status={:?}; stdout={:?}; stderr={:?}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let dynamic_json = webroot.join("dynamic.json");
    assert!(
        wait_for_file(&dynamic_json, Duration::from_secs(8)),
        "dynamic.json was not created; launch stderr={:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data = fs::read_to_string(&dynamic_json).expect("read generated dynamic.json");
    assert_json_scalar(&data, "last_match", "29");
    assert!(
        daemon.stop_and_wait(Duration::from_secs(5)),
        "daemon processes did not stop after SIGTERM"
    );
}

#[test]
fn read_only_no_server_mode_does_not_write_json_files() {
    let directory = TempDir::new().expect("create temporary test directory");
    let webroot = directory.path().join("web");
    let datastore = directory.path().join("data");
    fs::create_dir_all(&webroot).expect("create webroot");
    fs::create_dir_all(datastore.join("stat")).expect("create RRD stat directory");

    let config = write_config(
        directory.path(),
        "noserver-readonly.conf",
        &format!(
            "daemon.noserver=1\ndaemon.readonly=1\ndaemon.delay=1\ndaemon.timeout=5\ndaemon.datastore={}\ndaemon.webroot={}\ndynamic.1.source=/bin/echo 31\ndynamic.1.regexp=(\\d+)\ndynamic.1.name=readonly_metric\ndynamic.1.default=0\ndynamic.1.interval=1\n",
            datastore.display(),
            webroot.display()
        ),
    );
    let pid_file = directory.path().join("rpimonitor-readonly.pid");
    let daemon = BackgroundDaemon {
        pid_file: pid_file.clone(),
    };
    let output = run(
        &[
            OsString::from("-c"),
            config.into_os_string(),
            OsString::from("-b"),
            pid_file.into_os_string(),
        ],
        directory.path(),
    );
    assert!(
        matches!(output.status.code(), Some(0)),
        "daemon launch failed: status={:?}; stdout={:?}; stderr={:?}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    thread::sleep(Duration::from_millis(1500));
    for filename in [
        "static.json",
        "dynamic.json",
        "status.json",
        "page.json",
        "statistics.json",
        "friends.json",
        "menu.json",
        "addons.json",
        "version.json",
    ] {
        assert!(
            !webroot.join(filename).exists(),
            "read-only no-server mode must not write {filename}"
        );
    }

    assert!(
        daemon.stop_and_wait(Duration::from_secs(5)),
        "daemon processes did not stop after SIGTERM"
    );
}

#[test]
fn runtime_timeout_kills_slow_source_and_continues_processing() {
    let directory = TempDir::new().expect("create temporary test directory");
    let webroot = directory.path().join("web");
    let datastore = directory.path().join("data");
    fs::create_dir_all(&webroot).expect("create webroot");
    fs::create_dir_all(datastore.join("stat")).expect("create RRD stat directory");

    let config = write_config(
        directory.path(),
        "noserver-timeout.conf",
        &format!(
            "daemon.noserver=1\ndaemon.readonly=0\ndaemon.delay=1\ndaemon.timeout=1\ndaemon.datastore={}\ndaemon.webroot={}\ndynamic.1.source=/bin/sh -c 'exec /bin/sleep 10'\ndynamic.1.regexp=(\\d+)\ndynamic.1.name=slow_metric\ndynamic.1.default=0\ndynamic.1.interval=1\ndynamic.2.source=/bin/echo 37\ndynamic.2.regexp=(\\d+)\ndynamic.2.name=healthy_metric\ndynamic.2.default=0\ndynamic.2.interval=1\n",
            datastore.display(),
            webroot.display()
        ),
    );
    let pid_file = directory.path().join("rpimonitor-timeout.pid");
    let daemon = BackgroundDaemon {
        pid_file: pid_file.clone(),
    };
    let output = run(
        &[
            OsString::from("-c"),
            config.into_os_string(),
            OsString::from("-b"),
            pid_file.into_os_string(),
        ],
        directory.path(),
    );
    assert!(
        matches!(output.status.code(), Some(0)),
        "daemon launch failed: status={:?}; stdout={:?}; stderr={:?}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let dynamic_json = webroot.join("dynamic.json");
    assert!(
        wait_for_file(&dynamic_json, Duration::from_secs(8)),
        "dynamic.json was not created after the source timeout; launch stderr={:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data = fs::read_to_string(&dynamic_json).expect("read generated dynamic.json");
    assert_json_scalar(&data, "healthy_metric", "37");

    assert!(
        daemon.stop_and_wait(Duration::from_secs(5)),
        "daemon processes did not stop after SIGTERM"
    );
}

#[test]
fn readonly_web_server_serves_static_and_dynamic_json_over_http() {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    let directory = TempDir::new().expect("create temporary test directory");
    let datastore = directory.path().join("data");
    fs::create_dir_all(datastore.join("stat")).expect("create RRD stat directory");

    // Pick an available loopback port, then release it before starting the daemon.
    let probe = TcpListener::bind(("127.0.0.1", 0)).expect("reserve an ephemeral port");
    let port = probe.local_addr().expect("read ephemeral port").port();
    drop(probe);

    let sharedmemkey = 300000 + (std::process::id() % 100000) as u32;
    let config = write_config(
        directory.path(),
        "http-json.conf",
        &format!(
            "daemon.addr=127.0.0.1\ndaemon.port={port}\ndaemon.readonly=1\ndaemon.delay=1\ndaemon.sharedmemkey={sharedmemkey}\ndaemon.datastore={}\ndynamic.1.source=/bin/echo 43\ndynamic.1.regexp=(\\d+)\ndynamic.1.name=http_metric\ndynamic.1.default=0\ndynamic.1.interval=1\n",
            datastore.display()
        ),
    );
    let pid_file = directory.path().join("rpimonitor-http.pid");
    let daemon = BackgroundDaemon {
        pid_file: pid_file.clone(),
    };
    let output = run(
        &[
            OsString::from("-c"),
            config.into_os_string(),
            OsString::from("-b"),
            pid_file.into_os_string(),
        ],
        directory.path(),
    );
    assert!(
        matches!(output.status.code(), Some(0)),
        "daemon launch failed: status={:?}; stdout={:?}; stderr={:?}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    fn get(path: &str, port: u16) -> String {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            match TcpStream::connect(("127.0.0.1", port)) {
                Ok(mut stream) => {
                    stream
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .expect("set HTTP read timeout");
                    write!(stream, "GET {path} HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n")
                        .expect("write HTTP request");
                    let mut response = String::new();
                    stream
                        .read_to_string(&mut response)
                        .expect("read HTTP response");
                    return response;
                }
                Err(error) if Instant::now() < deadline => {
                    let _ = error;
                    thread::sleep(Duration::from_millis(100));
                }
                Err(error) => panic!("HTTP server did not accept {path}: {error}"),
            }
        }
    }

    let static_response = get("/static.json", port);
    assert!(
        static_response.starts_with("HTTP/1.1 200") || static_response.starts_with("HTTP/1.0 200"),
        "static.json should return HTTP 200; response={static_response:?}"
    );
    assert!(
        static_response.contains("hostname"),
        "static.json should contain static monitor data; response={static_response:?}"
    );

    let dynamic_response = get("/dynamic.json", port);
    assert!(
        dynamic_response.starts_with("HTTP/1.1 200")
            || dynamic_response.starts_with("HTTP/1.0 200"),
        "dynamic.json should return HTTP 200; response={dynamic_response:?}"
    );
    assert!(
        dynamic_response.contains("http_metric") && dynamic_response.contains("43"),
        "dynamic.json should expose the configured dynamic metric; response={dynamic_response:?}"
    );

    assert!(
        daemon.stop_and_wait(Duration::from_secs(5)),
        "daemon processes did not stop after SIGTERM"
    );
}

#[test]
fn readonly_web_server_rejects_unknown_http_path() {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    let directory = TempDir::new().expect("create temporary test directory");
    let datastore = directory.path().join("data");
    fs::create_dir_all(datastore.join("stat")).expect("create RRD stat directory");

    let probe = TcpListener::bind(("127.0.0.1", 0)).expect("reserve an ephemeral port");
    let port = probe.local_addr().expect("read ephemeral port").port();
    drop(probe);

    let sharedmemkey = 400000 + (std::process::id() % 100000) as u32;
    let config = write_config(
        directory.path(),
        "http-404.conf",
        &format!(
            "daemon.addr=127.0.0.1\ndaemon.port={port}\ndaemon.readonly=1\ndaemon.delay=1\ndaemon.sharedmemkey={sharedmemkey}\ndaemon.datastore={}\n",
            datastore.display()
        ),
    );
    let pid_file = directory.path().join("rpimonitor-http-404.pid");
    let daemon = BackgroundDaemon {
        pid_file: pid_file.clone(),
    };
    let output = run(
        &[
            OsString::from("-c"),
            config.into_os_string(),
            OsString::from("-b"),
            pid_file.into_os_string(),
        ],
        directory.path(),
    );
    assert!(
        matches!(output.status.code(), Some(0)),
        "daemon launch failed: status={:?}; stdout={:?}; stderr={:?}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let response = {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            match TcpStream::connect(("127.0.0.1", port)) {
                Ok(mut stream) => {
                    stream
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .expect("set HTTP read timeout");
                    write!(
                        stream,
                        "GET /not-a-real-endpoint HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n"
                    )
                    .expect("write HTTP request");
                    let mut response = String::new();
                    stream
                        .read_to_string(&mut response)
                        .expect("read HTTP response");
                    break response;
                }
                Err(error) if Instant::now() < deadline => {
                    let _ = error;
                    thread::sleep(Duration::from_millis(100));
                }
                Err(error) => panic!("HTTP server did not start accepting requests: {error}"),
            }
        }
    };

    assert!(
        response.starts_with("HTTP/1.1 404") || response.starts_with("HTTP/1.0 404"),
        "unknown endpoint should return HTTP 404; response={response:?}"
    );
    assert!(
        daemon.stop_and_wait(Duration::from_secs(5)),
        "daemon processes did not stop after SIGTERM"
    );
}

#[test]
fn web_server_serves_existing_static_files_from_webroot() {
    use std::io::{Read, Write};
    use std::net::{TcpListener, TcpStream};

    let directory = TempDir::new().expect("create temporary test directory");
    let webroot = directory.path().join("web");
    let datastore = directory.path().join("data");
    fs::create_dir_all(&webroot).expect("create webroot");
    fs::create_dir_all(datastore.join("stat")).expect("create RRD stat directory");
    let status_marker = b"rpimonitor-status-page-e2e";
    fs::write(webroot.join("status.html"), status_marker).expect("write status page fixture");
    let marker = b"rpimonitor-static-file-e2e";
    fs::write(webroot.join("favicon.ico"), marker).expect("write fixture file");
    let addon = webroot.join("addons").join("sample");
    fs::create_dir_all(&addon).expect("create addon directory");
    let addon_marker = b"rpimonitor-addon-file-e2e";
    fs::write(addon.join("widget.js"), addon_marker).expect("write addon fixture");
    let outside_marker = b"rpimonitor-outside-file-e2e";
    let outside = directory.path().join("outside.js");
    fs::write(&outside, outside_marker).expect("write outside fixture");
    std::os::unix::fs::symlink(&outside, addon.join("escape.js"))
        .expect("create addon symlink escaping webroot");
    let image_dir = webroot.join("img");
    fs::create_dir_all(&image_dir).expect("create image directory");
    let image_marker = b"rpimonitor-image-file-e2e";
    fs::write(image_dir.join("custom.png"), image_marker).expect("write image fixture");

    let probe = TcpListener::bind(("127.0.0.1", 0)).expect("reserve an ephemeral port");
    let port = probe.local_addr().expect("read ephemeral port").port();
    drop(probe);

    let config = write_config(
        directory.path(),
        "http-file.conf",
        &format!(
            "daemon.addr=127.0.0.1\ndaemon.port={port}\ndaemon.noserver=0\ndaemon.readonly=0\ndaemon.delay=1\ndaemon.timeout=5\ndaemon.datastore={}\ndaemon.webroot={}\nweb.status.1.title=System Status\nweb.statistics.1.title=Trend Statistics\ndynamic.1.name=served_metric\ndynamic.1.source=/bin/echo 42\ndynamic.1.regexp=(\\d+)\ndynamic.1.rrd=GAUGE\ndynamic.1.interval=1\n",
            datastore.display(),
            webroot.display()
        ),
    );
    let pid_file = directory.path().join("rpimonitor-http-file.pid");
    let daemon = BackgroundDaemon {
        pid_file: pid_file.clone(),
    };
    let output = run(
        &[
            OsString::from("-c"),
            config.into_os_string(),
            OsString::from("-b"),
            pid_file.into_os_string(),
        ],
        directory.path(),
    );
    assert!(
        matches!(output.status.code(), Some(0)),
        "daemon launch failed: status={:?}; stdout={:?}; stderr={:?}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    let get = |path: &str| {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            match TcpStream::connect(("127.0.0.1", port)) {
                Ok(mut stream) => {
                    stream
                        .set_read_timeout(Some(Duration::from_secs(2)))
                        .expect("set HTTP read timeout");
                    write!(stream, "GET {path} HTTP/1.0\r\nHost: 127.0.0.1\r\n\r\n")
                        .expect("write HTTP request");
                    let mut response = Vec::new();
                    stream
                        .read_to_end(&mut response)
                        .expect("read HTTP response");
                    return response;
                }
                Err(error) if Instant::now() < deadline => {
                    let _ = error;
                    thread::sleep(Duration::from_millis(100));
                }
                Err(error) => panic!("HTTP server did not accept {path}: {error}"),
            }
        }
    };

    let root_response = get("/");
    let root_text = String::from_utf8_lossy(&root_response);
    assert!(
        root_text.starts_with("HTTP/1.1 200") || root_text.starts_with("HTTP/1.0 200"),
        "root page should return HTTP 200; response={root_text:?}"
    );
    assert!(
        root_response
            .windows(status_marker.len())
            .any(|window| window == status_marker),
        "root page should serve status.html; response={root_text:?}"
    );

    let favicon_response = get("/favicon.ico");
    let favicon_text = String::from_utf8_lossy(&favicon_response);
    assert!(
        favicon_text.starts_with("HTTP/1.1 200") || favicon_text.starts_with("HTTP/1.0 200"),
        "existing favicon should return HTTP 200; response={favicon_text:?}"
    );
    assert!(
        favicon_response
            .windows(marker.len())
            .any(|window| window == marker),
        "HTTP response should contain the fixture file bytes; response={favicon_text:?}"
    );

    let addon_response = get("/addons/sample/widget.js");
    let addon_text = String::from_utf8_lossy(&addon_response);
    assert!(
        addon_text.starts_with("HTTP/1.1 200") || addon_text.starts_with("HTTP/1.0 200"),
        "addon asset should return HTTP 200; response={addon_text:?}"
    );
    assert!(
        addon_response
            .windows(addon_marker.len())
            .any(|window| window == addon_marker),
        "addon endpoint should return the addon file bytes; response={addon_text:?}"
    );

    let image_response = get("/img/custom.png");
    let image_text = String::from_utf8_lossy(&image_response);
    assert!(
        image_text.starts_with("HTTP/1.1 200") || image_text.starts_with("HTTP/1.0 200"),
        "webroot PNG should return HTTP 200; response={image_text:?}"
    );
    assert!(
        image_response
            .windows(image_marker.len())
            .any(|window| window == image_marker),
        "webroot image endpoint should return the image file bytes; response={image_text:?}"
    );

    let rrd_response = get("/stat/empty.rrd");
    let rrd_text = String::from_utf8_lossy(&rrd_response);
    assert!(
        rrd_text.starts_with("HTTP/1.1 200") || rrd_text.starts_with("HTTP/1.0 200"),
        "existing RRD file should return HTTP 200; response={rrd_text:?}"
    );
    let header_end = rrd_response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("HTTP response should contain a header/body separator");
    assert!(
        rrd_response[header_end + 4..].starts_with(b"RRD"),
        "datastore RRD endpoint should return the RRD file bytes; response={rrd_text:?}"
    );

    let dynamic_rrd_response = get("/stat/served_metric.rrd");
    let dynamic_rrd_text = String::from_utf8_lossy(&dynamic_rrd_response);
    assert!(
        dynamic_rrd_text.starts_with("HTTP/1.1 200")
            || dynamic_rrd_text.starts_with("HTTP/1.0 200"),
        "configured dynamic RRD should be included in the server paths; \
         response={dynamic_rrd_text:?}"
    );
    let header_end = dynamic_rrd_response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("HTTP response should contain a header/body separator");
    assert!(
        dynamic_rrd_response[header_end + 4..].starts_with(b"RRD"),
        "configured dynamic RRD endpoint should return an RRD file; \
         response={dynamic_rrd_text:?}"
    );

    let missing_rrd_response = get("/stat/missing.rrd");
    let missing_rrd_text = String::from_utf8_lossy(&missing_rrd_response);
    assert!(
        missing_rrd_text.starts_with("HTTP/1.1 200")
            || missing_rrd_text.starts_with("HTTP/1.0 200"),
        "missing RRD should fall back to empty.rrd; response={missing_rrd_text:?}"
    );
    let header_end = missing_rrd_response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .expect("HTTP response should contain a header/body separator");
    assert!(
        missing_rrd_response[header_end + 4..].starts_with(b"RRD"),
        "missing RRD fallback should return empty RRD bytes; response={missing_rrd_text:?}"
    );

    let menu_response = get("/menu.json");
    let menu_text = String::from_utf8_lossy(&menu_response);
    assert!(
        menu_text.starts_with("HTTP/1.1 200") || menu_text.starts_with("HTTP/1.0 200"),
        "menu.json should return HTTP 200; response={menu_text:?}"
    );
    assert!(
        menu_text.contains("System Status") && menu_text.contains("Trend Statistics"),
        "menu endpoint should expose the configured navigation entries; response={menu_text:?}"
    );

    for path in [
        "/addons/../../outside.js",
        "/addons/sample/escape.js",
        "/../outside.js",
    ] {
        let response = get(path);
        let response_text = String::from_utf8_lossy(&response);
        assert!(
            response_text.starts_with("HTTP/1.1 404")
                || response_text.starts_with("HTTP/1.0 404"),
            "path traversal request should return HTTP 404; path={path}; response={response_text:?}"
        );
        assert!(
            !response
                .windows(outside_marker.len())
                .any(|window| window == outside_marker),
            "path traversal request must not expose outside file; path={path}; response={response_text:?}"
        );
    }

    let prefixed_addon_response = get("/prefix/addons/sample/widget.js");
    let prefixed_addon_text = String::from_utf8_lossy(&prefixed_addon_response);
    assert!(
        prefixed_addon_text.starts_with("HTTP/1.1 404")
            || prefixed_addon_text.starts_with("HTTP/1.0 404"),
        "addon path must be fully matched; response={prefixed_addon_text:?}"
    );
    assert!(
        !prefixed_addon_response
            .windows(addon_marker.len())
            .any(|window| window == addon_marker),
        "prefixed addon path must not serve addon file; response={prefixed_addon_text:?}"
    );

    assert!(
        daemon.stop_and_wait(Duration::from_secs(5)),
        "daemon processes did not stop after SIGTERM"
    );
}

#[test]
fn dynamic_metric_inherits_default_interval_at_runtime() {
    use std::os::unix::fs::PermissionsExt;

    let directory = TempDir::new().expect("create temporary test directory");
    let webroot = directory.path().join("web");
    let datastore = directory.path().join("data");
    fs::create_dir_all(&webroot).expect("create webroot");
    fs::create_dir_all(datastore.join("stat")).expect("create RRD stat directory");

    let runs = directory.path().join("runs");
    let source = directory.path().join("metric-source");
    fs::write(
        &source,
        format!(
            "#!/bin/sh\nprintf '%s\\n' \"$(/bin/date +%s)\" >> '{}'\nprintf '42\\n'\n",
            runs.display()
        ),
    )
    .expect("write metric source");
    let mut permissions = fs::metadata(&source)
        .expect("read metric source permissions")
        .permissions();
    permissions.set_mode(0o755);
    fs::set_permissions(&source, permissions).expect("make metric source executable");

    let config = write_config(
        directory.path(),
        "dynamic-interval.conf",
        &format!(
            "daemon.noserver=1\ndaemon.readonly=0\ndaemon.delay=1\ndaemon.timeout=5\ndaemon.defaultinterval=3\ndaemon.datastore={}\ndaemon.webroot={}\ndynamic.1.source={}\ndynamic.1.regexp=(\\d+)\ndynamic.1.name=interval_metric\ndynamic.1.default=0\n",
            datastore.display(),
            webroot.display(),
            source.display()
        ),
    );
    let pid_file = directory.path().join("rpimonitor-dynamic-interval.pid");
    let daemon = BackgroundDaemon {
        pid_file: pid_file.clone(),
    };
    let output = run(
        &[
            OsString::from("-c"),
            config.into_os_string(),
            OsString::from("-b"),
            pid_file.into_os_string(),
        ],
        directory.path(),
    );
    assert!(
        matches!(output.status.code(), Some(0)),
        "daemon launch failed: status={:?}; stdout={:?}; stderr={:?}",
        output.status.code(),
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );

    assert!(
        wait_for_file(&runs, Duration::from_secs(8)),
        "dynamic source was never run; launch stderr={:?}",
        String::from_utf8_lossy(&output.stderr)
    );
    let deadline = Instant::now() + Duration::from_secs(8);
    let run_times = loop {
        let run_times = fs::read_to_string(&runs)
            .expect("read metric source invocation log")
            .lines()
            .map(|line| line.parse::<u64>().expect("parse invocation timestamp"))
            .collect::<Vec<_>>();
        if run_times.len() >= 2 {
            break run_times;
        }
        assert!(
            Instant::now() < deadline,
            "dynamic source did not run a second time at inherited interval 3"
        );
        thread::sleep(Duration::from_millis(50));
    };

    assert!(
        run_times[1] - run_times[0] >= 2,
        "dynamic source ran twice too soon for its configured 3-second interval"
    );
    assert!(
        daemon.interrupt_and_wait(Duration::from_secs(5)),
        "daemon processes did not stop after SIGINT"
    );
}
