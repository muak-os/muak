//! Command line interface for reconcile-codegen.

#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::ffi::{OsStr, OsString};
use std::io::Write as _;
use std::path::PathBuf;

const USAGE: &str = "Usage: reconcile-codegen --file <definition.toml> [--kind <Kind>]\n       reconcile-codegen --help\n\nGenerate typed Rust serde wire structs from reconcile definition TOML schemas.\nThe output is a standalone generated Rust module file with inner docs; include it at\nmodule scope with `mod` or `#[path]` instead of pasting below existing items.\nConsumer crates require serde with derive support and serde_json.\n\nOptions:\n  --file <path>   Path to definition.toml\n  --kind <alias>  Generate only the kind matching kind, plural, singular, or short alias\n  -h, --help      Show this usage message\n";

#[derive(Debug, PartialEq, Eq)]
enum Command {
    Help,
    Generate { file: PathBuf, kind: Option<String> },
}

fn main() -> std::process::ExitCode {
    match run(std::env::args_os().skip(1)) {
        Ok(output) => write_stdout(&output),
        Err(error) => write_stderr(&format!("{error}\n")),
    }
}

fn run<I: IntoIterator<Item = OsString>>(args: I) -> Result<String, String> {
    let command = parse_args(args).map_err(|error| format!("error: {error}\n\n{USAGE}"))?;
    match command {
        Command::Help => Ok(String::from(USAGE)),
        Command::Generate { file, kind } => {
            reconcile_codegen::generate_file(&file, kind.as_deref())
                .map_err(|error| format!("error: {error}\n\n{USAGE}"))
        }
    }
}

fn parse_args<I: IntoIterator<Item = OsString>>(args: I) -> Result<Command, String> {
    let mut file: Option<PathBuf> = None;
    let mut kind: Option<String> = None;
    let mut args = args.into_iter();
    while let Some(argument) = args.next() {
        if argument == "-h" || argument == "--help" {
            return Ok(Command::Help);
        }
        if argument == "--file" {
            let value = next_os(&mut args, "--file requires a path")?;
            set_file_once(&mut file, "--file", PathBuf::from(value))?;
            continue;
        }
        if argument == "--kind" {
            let value = kind_value(next_os(&mut args, "--kind requires an alias")?)?;
            set_kind_once(&mut kind, "--kind", &value)?;
            continue;
        }
        parse_inline(&argument, &mut file, &mut kind)?;
    }
    let Some(file) = file else {
        return Err(String::from("missing required --file <definition.toml>"));
    };

    Ok(Command::Generate { file, kind })
}

fn next_os<I: Iterator<Item = OsString>>(args: &mut I, missing: &str) -> Result<OsString, String> {
    args.next().ok_or_else(|| String::from(missing))
}

fn kind_value(value: OsString) -> Result<String, String> {
    value
        .into_string()
        .map_err(|_invalid| String::from("--kind requires a UTF-8 alias"))
}

fn parse_inline(
    argument: &OsStr,
    file: &mut Option<PathBuf>,
    kind: &mut Option<String>,
) -> Result<(), String> {
    let Some(text) = argument.to_str() else {
        return Err(String::from("arguments must be valid UTF-8"));
    };
    if let Some(value) = text.strip_prefix("--file=") {
        return set_file_once(file, "--file", PathBuf::from(value));
    }
    if let Some(value) = text.strip_prefix("--kind=") {
        return set_kind_once(kind, "--kind", value);
    }

    Err(format!("unknown argument `{text}`"))
}

fn set_file_once(slot: &mut Option<PathBuf>, flag: &str, value: PathBuf) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!("{flag} may be specified only once"));
    }
    if value.as_os_str().is_empty() {
        return Err(format!("{flag} requires a non-empty value"));
    }
    *slot = Some(value);

    Ok(())
}

fn set_kind_once(slot: &mut Option<String>, flag: &str, value: &str) -> Result<(), String> {
    if slot.is_some() {
        return Err(format!("{flag} may be specified only once"));
    }
    if value.is_empty() {
        return Err(format!("{flag} requires a non-empty value"));
    }
    *slot = Some(value.to_owned());

    Ok(())
}

fn write_stdout(text: &str) -> std::process::ExitCode {
    let mut stdout = std::io::stdout().lock();
    match stdout.write_all(text.as_bytes()) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(_) => std::process::ExitCode::FAILURE,
    }
}

fn write_stderr(text: &str) -> std::process::ExitCode {
    let mut stderr = std::io::stderr().lock();
    stderr.write_all(text.as_bytes()).unwrap_or_default();
    std::process::ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::{AtomicUsize, Ordering};
    use std::ffi::OsString;
    use std::path::PathBuf;

    use super::{Command, parse_args, run};

    static NEXT_TEMP: AtomicUsize = AtomicUsize::new(0);

    const THING_DEFINITION: &str = r#"api_version = "muak.dev/v1"

[[definition]]
api_version = "example.muak.dev/v1"
kind = "Thing"
plural = "things"
singular = "thing"
short_names = ["th"]

[definition.spec_schema]
type = "object"
additionalProperties = false
properties = { count = { type = "integer" } }
"#;

    fn temp_definition(source: &str) -> PathBuf {
        let index = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "reconcile-codegen-cli-{}-{index}.toml",
            std::process::id()
        ));
        std::fs::write(&path, source).unwrap();
        path
    }

    fn os_args(items: &[&str]) -> Vec<OsString> {
        items.iter().map(|item| OsString::from(*item)).collect()
    }

    #[test]
    fn parses_file_and_kind_arguments() {
        // ARRANGE
        let plain = os_args(&["--file", "definition.toml"]);
        let with_kind = os_args(&["--kind", "Link", "--file", "definition.toml"]);
        let equals = os_args(&["--file=definition.toml", "--kind=ln"]);

        // ACT
        let plain = parse_args(plain);
        let with_kind = parse_args(with_kind);
        let equals = parse_args(equals);

        // ASSERT
        assert_eq!(
            plain,
            Ok(Command::Generate {
                file: PathBuf::from("definition.toml"),
                kind: None,
            })
        );
        assert_eq!(
            with_kind,
            Ok(Command::Generate {
                file: PathBuf::from("definition.toml"),
                kind: Some(String::from("Link")),
            })
        );
        assert_eq!(
            equals,
            Ok(Command::Generate {
                file: PathBuf::from("definition.toml"),
                kind: Some(String::from("ln")),
            })
        );
    }

    #[test]
    fn parses_help_and_rejects_invalid_arguments() {
        // ARRANGE
        let help = os_args(&["--help"]);
        let short_help = os_args(&["-h"]);
        let missing_file = os_args(&[]);
        let missing_value = os_args(&["--file"]);
        let duplicate = os_args(&["--file", "a.toml", "--file", "b.toml"]);
        let unknown = os_args(&["--bogus"]);
        let empty = os_args(&["--file="]);

        // ACT
        let help = parse_args(help);
        let short_help = parse_args(short_help);
        let missing_file = parse_args(missing_file);
        let missing_value = parse_args(missing_value);
        let duplicate = parse_args(duplicate);
        let unknown = parse_args(unknown);
        let empty = parse_args(empty);

        // ASSERT
        assert_eq!(help, Ok(Command::Help));
        assert_eq!(short_help, Ok(Command::Help));
        assert_eq!(
            missing_file,
            Err(String::from("missing required --file <definition.toml>"))
        );
        assert_eq!(missing_value, Err(String::from("--file requires a path")));
        assert_eq!(
            duplicate,
            Err(String::from("--file may be specified only once"))
        );
        assert_eq!(unknown, Err(String::from("unknown argument `--bogus`")));
        assert_eq!(
            empty,
            Err(String::from("--file requires a non-empty value"))
        );
    }

    #[test]
    fn runs_help_and_reports_file_errors() {
        // ARRANGE
        let missing_path = std::env::temp_dir().join("reconcile-codegen-missing-file.toml");
        let malformed_path = temp_definition("api_version = \n");

        // ACT
        let help = run(os_args(&["--help"]));
        let missing = run(vec![
            OsString::from("--file"),
            missing_path.into_os_string(),
        ]);
        let malformed = run(vec![
            OsString::from("--file"),
            malformed_path.clone().into_os_string(),
        ]);
        let _removed = std::fs::remove_file(&malformed_path);

        // ASSERT
        assert!(help.unwrap().contains("Usage: reconcile-codegen"));
        let missing = missing.unwrap_err();
        assert!(missing.contains("failed to read definition file"));
        assert!(missing.contains("Usage: reconcile-codegen"));
        let malformed = malformed.unwrap_err();
        assert!(malformed.contains("TOML parse error"));
        assert!(malformed.contains("reconcile-codegen-cli-"));
    }

    #[test]
    fn runs_generation_for_file_and_selector() {
        // ARRANGE
        let path = temp_definition(THING_DEFINITION);
        let file = path.clone().into_os_string();

        // ACT
        let generated = run(vec![
            OsString::from("--file"),
            file.clone(),
            OsString::from("--kind"),
            OsString::from("th"),
        ]);
        let unknown = run(vec![
            OsString::from("--file"),
            file,
            OsString::from("--kind"),
            OsString::from("missing"),
        ]);
        let _removed = std::fs::remove_file(&path);

        // ASSERT
        let generated = generated.unwrap();
        assert!(generated.contains("pub mod thing {"));
        assert!(generated.contains("pub const KIND: &str = \"Thing\";"));
        assert!(generated.contains("pub count: Option<i64>,"));
        let unknown = unknown.unwrap_err();
        assert!(unknown.contains("unknown kind selector `missing`"));
        assert!(unknown.contains("Usage: reconcile-codegen"));
    }

    #[cfg(unix)]
    #[test]
    fn preserves_non_utf8_file_paths() {
        use std::os::unix::ffi::OsStringExt as _;

        // ARRANGE
        let directory = std::env::temp_dir();
        let mut name = format!("reconcile-codegen-cli-{}-", std::process::id()).into_bytes();
        name.push(0xFF);
        name.extend_from_slice(b".toml");
        let path = directory.join(OsString::from_vec(name));
        std::fs::write(&path, THING_DEFINITION).unwrap();
        let file = path.clone().into_os_string();

        // ACT
        let generated = run(vec![OsString::from("--file"), file.clone()]);
        let parsed = parse_args(vec![OsString::from("--file"), file]);
        let _removed = std::fs::remove_file(&path);

        // ASSERT
        assert!(generated.unwrap().contains("pub mod thing {"));
        assert_eq!(
            parsed,
            Ok(Command::Generate {
                file: path,
                kind: None,
            })
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_non_utf8_flags_and_kind_values() {
        use std::os::unix::ffi::OsStringExt as _;

        // ARRANGE
        let flag = OsString::from_vec(vec![0xFF]);
        let kind = vec![OsString::from("--kind"), OsString::from_vec(vec![0xFF])];

        // ACT
        let parsed_flag = parse_args(vec![flag]);
        let parsed_kind = parse_args(kind);

        // ASSERT
        assert_eq!(
            parsed_flag,
            Err(String::from("arguments must be valid UTF-8"))
        );
        assert_eq!(
            parsed_kind,
            Err(String::from("--kind requires a UTF-8 alias"))
        );
    }
}
