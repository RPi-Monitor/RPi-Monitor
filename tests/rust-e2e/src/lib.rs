use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

const PERL_BINARY_RELATIVE_PATH: &str = "src/usr/bin/rpimonitord";
const RUST_BINARY_RELATIVE_PATH: &str = "target/debug/rpimonitord";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sut {
    Perl,
    Rust,
}

impl Sut {
    fn from_environment() -> Self {
        match env::var("RPIMONITOR_E2E_SUT") {
            Ok(value) if value == "rust" => Self::Rust,
            Ok(value) if value == "perl" => Self::Perl,
            Ok(value) => panic!("unsupported RPIMONITOR_E2E_SUT value: {value:?}"),
            Err(env::VarError::NotPresent) => Self::Perl,
            Err(error) => panic!("invalid RPIMONITOR_E2E_SUT: {error}"),
        }
    }
}

/// Resolve the repository root from this standalone Cargo package.
pub fn repository_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("resolve repository root")
        .to_path_buf()
}

/// Absolute path to the rpimonitord executable selected for the test run.
pub fn binary_path() -> PathBuf {
    match Sut::from_environment() {
        Sut::Perl => repository_root().join(PERL_BINARY_RELATIVE_PATH),
        Sut::Rust => repository_root().join(RUST_BINARY_RELATIVE_PATH),
    }
}

pub use tempfile::TempDir;

/// Write a test configuration file and return its path.
pub fn write_config(directory: &Path, name: &str, content: &str) -> PathBuf {
    let path = directory.join(name);
    fs::write(&path, content).expect("write test configuration");
    path
}

/// Run rpimonitord with isolated environment settings.
/// If PERL_COVERAGE=1, launch it through Devel::Cover as the Python harness does.
/// PERL_COVERAGE_DB overrides the coverage database path.
fn command(program: &Path, args: &[OsString], working_dir: &Path) -> Command {
    let root = repository_root();
    let binary = binary_path();
    assert!(
        binary.is_file(),
        "rpimonitord executable not found at {}",
        binary.display()
    );

    let mut command = if env::var("PERL_COVERAGE").as_deref() == Ok("1") {
        let coverage_db = env::var_os("PERL_COVERAGE_DB")
            .map(PathBuf::from)
            .unwrap_or_else(|| root.join("tests/cover_db"));
        let coverage_options = format!(
            "-MDevel::Cover=-db,{},-silent,1,+ignore,perl_unit\\.pl",
            coverage_db.display()
        );
        let mut cmd = Command::new("perl");
        let coverage_support = Path::new(env!("CARGO_MANIFEST_DIR")).join("support");
        cmd.arg(coverage_options)
            .arg(format!("-I{}", coverage_support.display()))
            .arg("-MDevel::Cover::Signal");
        if program.file_name() == Some(OsStr::new("rpimonitord-snmp")) && program.is_symlink() {
            cmd.arg("-e")
                .arg("$0 = shift; my $script = shift; do $script or die $@ || $!;")
                .arg("--")
                .arg(program)
                .arg(&binary);
        } else {
            cmd.arg(program);
        }
        cmd.args(args);
        cmd
    } else {
        let mut cmd = Command::new(program);
        cmd.args(args);
        cmd
    };

    command.current_dir(working_dir).env_clear();
    for key in ["PATH", "HOME"] {
        if let Some(value) = env::var_os(key) {
            command.env(key, value);
        }
    }
    command
        .env("LC_ALL", "C")
        .env("LANGUAGE", "C")
        .env("LANG", "C")
        .env("LC_CTYPE", "C");
    command
}

pub fn run(args: &[OsString], working_dir: &Path) -> Output {
    command(&binary_path(), args, working_dir)
        .output()
        .expect("launch rpimonitord")
}

/// Run rpimonitord with scripted standard input and isolated environment settings.
pub fn run_with_stdin(args: &[OsString], working_dir: &Path, input: &[u8]) -> Output {
    run_program_with_stdin(&binary_path(), args, working_dir, input)
}

/// Run a named rpimonitord entry point with scripted standard input.
pub fn run_program_with_stdin(
    program: &Path,
    args: &[OsString],
    working_dir: &Path,
    input: &[u8],
) -> Output {
    let mut child = command(program, args, working_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("launch rpimonitord");
    child
        .stdin
        .take()
        .expect("open rpimonitord stdin")
        .write_all(input)
        .expect("write scripted stdin");
    child.wait_with_output().expect("wait for rpimonitord")
}
