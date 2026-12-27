use std::env;
use std::ffi::{OsStr, OsString};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};

use serde_json::Value;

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

    configure_isolated_environment(&mut command, working_dir);
    command
}

fn configure_isolated_environment(command: &mut Command, working_dir: &Path) {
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
}

pub fn run(args: &[OsString], working_dir: &Path) -> Output {
    command(&binary_path(), args, working_dir)
        .output()
        .expect("launch rpimonitord")
}

/// Run an explicit rpimonitord executable with isolated environment settings.
///
/// Unlike [`run`], this does not select the SUT from `RPIMONITOR_E2E_SUT` or
/// wrap the process with Devel::Cover.
pub fn run_direct(program: &Path, args: &[OsString], working_dir: &Path) -> Output {
    let mut command = Command::new(program);
    command.args(args);
    configure_isolated_environment(&mut command, working_dir);
    command.output().expect("launch rpimonitord")
}

/// Run rpimonitord with scripted standard input and isolated environment settings.
pub fn run_with_stdin(args: &[OsString], working_dir: &Path, input: &[u8]) -> Output {
    run_program_with_stdin(&binary_path(), args, working_dir, input)
}

/// Parse a `-s`/`--show` configuration dump into canonical JSON.
///
/// Rust emits JSON directly. The Perl reference still emits `Data::Dumper`
/// text, which is converted through Perl itself and expanded into the same
/// semantic representation. Numeric scalars are normalized to strings because
/// Perl does not distinguish numbers from text scalars in its model.
pub fn parse_configuration_dump(stdout: &[u8]) -> Value {
    let text = std::str::from_utf8(stdout).expect("configuration dump should be UTF-8");
    let value = if text.trim_start().starts_with('{') {
        serde_json::from_str(text).expect("parse Rust configuration JSON dump")
    } else {
        parse_perl_dump(text)
    };
    normalize_scalars(value)
}

fn parse_perl_dump(text: &str) -> Value {
    let mut child = Command::new("perl")
        .args(["-e", PERL_DUMP_TO_JSON])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("launch perl to convert Data::Dumper output");
    child
        .stdin
        .take()
        .expect("open perl stdin")
        .write_all(text.as_bytes())
        .expect("write Data::Dumper output to perl");
    let output = child.wait_with_output().expect("wait for perl conversion");
    assert!(
        output.status.success(),
        "Data::Dumper conversion failed: status={:?}; stderr={}",
        output.status.code(),
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).expect("parse converted Perl configuration JSON")
}

fn normalize_scalars(value: Value) -> Value {
    match value {
        Value::Number(number) => Value::String(number.to_string()),
        Value::Array(items) => Value::Array(items.into_iter().map(normalize_scalars).collect()),
        Value::Object(entries) => Value::Object(
            entries
                .into_iter()
                .map(|(key, item)| (key, normalize_scalars(item)))
                .collect(),
        ),
        other => other,
    }
}

const PERL_DUMP_TO_JSON: &str = r#"
use strict;
use warnings;
use JSON;
use Scalar::Util qw(reftype);

binmode STDIN, ':encoding(UTF-8)';

local $/;
my $src = <STDIN>;
my $sentinel = '__RPIMONITOR_REF_';
$sentinel .= '_' while index($src, $sentinel) >= 0;
my @refs;
$src =~ s/\$VAR1->((?:\{(?:'(?:\\.|[^'])*'|\d+)\}|\[\d+\])+)/push_ref($1)/ge;
my $VAR1;
eval $src or die $@;
my $resolved = resolve($VAR1);
print JSON->new->canonical->utf8->allow_nonref->encode($resolved);

sub push_ref {
    my ($path) = @_;
    push @refs, $path;
    return '"' . $sentinel . $#refs . '__"';
}

sub resolve_path {
    my ($path) = @_;
    my $node = $VAR1;
    while ($path =~ /\G(?:\{'((?:\\.|[^'])*)'\}|\[(\d+)\])/gc) {
        if (defined $1) {
            my $key = $1;
            $key =~ s/\\(.)/$1/g;
            $node = $node->{$key};
        } else {
            $node = $node->[$2];
        }
    }
    return $node;
}

sub resolve {
    my ($node) = @_;
    my $t = reftype($node);
    if (!defined $t) {
        if (defined $node && $node =~ /^\Q$sentinel\E(\d+)__$/) {
            return resolve(resolve_path($refs[$1]));
        }
        return $node;
    }
    if ($t eq 'HASH') {
        my %out;
        for my $k (keys %$node) {
            $out{$k} = resolve($node->{$k});
        }
        return \%out;
    }
    if ($t eq 'ARRAY') {
        return [ map { resolve($_) } @$node ];
    }
    return $node;
}
"#;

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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn converts_perl_data_dumper_output_and_expands_shared_references() {
        let dump = r#"$VAR1 = bless( {
  'text' => 'x\'y\\z',
  'number' => 42,
  'accent' => 'café',
  'list' => [
    {
      'name' => 'load'
    },
    undef,
    '0'
  ],
  'shared' => $VAR1->{'list'}[0],
  'empty' => {},
  'none' => undef
}, 'Configuration' );
"#;
        let value = parse_configuration_dump(dump.as_bytes());
        assert_eq!(
            value,
            json!({
                "text": "x'y\\z",
                "number": "42",
                "accent": "café",
                "list": [{"name": "load"}, null, "0"],
                "shared": {"name": "load"},
                "empty": {},
                "none": null
            })
        );
    }

    #[test]
    fn preserves_values_that_match_the_reference_marker_prefix() {
        let dump = r#"$VAR1 = bless( {
  'literal' => '__RPIMONITOR_REF_0__',
  'list' => [
    {
      'name' => 'load'
    }
  ],
  'shared' => $VAR1->{'list'}[0]
}, 'Configuration' );
"#;
        let value = parse_configuration_dump(dump.as_bytes());
        assert_eq!(
            value,
            json!({
                "literal": "__RPIMONITOR_REF_0__",
                "list": [{"name": "load"}],
                "shared": {"name": "load"}
            })
        );
    }
}
