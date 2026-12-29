//! Loads service definitions from files on disk.

use core::iter::Peekable;
use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use sandbox::probe;
use serde::Deserialize;

use crate::confinement::Sandbox;
use crate::socket_spec::{self, SocketDeclaration};

const SERVICES_DIR: &str = "/etc/services";

/// Parsed service definition and its confinement table.
#[derive(Clone, Debug, Deserialize)]
pub(crate) struct Definition {
    pub(crate) name: String,
    pub(crate) command: String,
    #[serde(default)]
    pub(crate) depends_on: Vec<String>,
    #[serde(default)]
    pub(crate) sandbox: Option<Sandbox>,
    #[serde(default)]
    pub(crate) socket: Vec<SocketDeclaration>,
}

/// Core service definitions paired with their adapter-owned sandbox and socket tables.
pub(crate) struct Loaded {
    pub(crate) services: Vec<granola_supervisor::service::Service>,
    pub(crate) sandboxes: HashMap<String, Sandbox>,
    pub(crate) sockets: HashMap<String, Vec<SocketDeclaration>>,
}

/// Reads all service files in `dir` and returns their parsed contents.
pub(crate) fn scan_services(dir: &Path, caps: probe::Capabilities) -> Result<Vec<Definition>> {
    let mut files = Vec::new();
    let read_dir =
        std::fs::read_dir(dir).with_context(|| format!("Failed to read dir: {}", dir.display()))?;
    for entry in read_dir {
        let entry = entry.with_context(|| "Failed to read directory entry")?;
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("service") {
            continue;
        }
        if let Some(svc) = read_service_file(&path, caps)? {
            files.push(svc);
        }
    }
    socket_spec::validate_unique_paths(
        files
            .iter()
            .map(|svc| (svc.name.as_str(), svc.socket.as_slice())),
    )?;

    Ok(files)
}

fn read_service_file(path: &Path, caps: probe::Capabilities) -> Result<Option<Definition>> {
    let Some(content) = std::fs::read_to_string(path)
        .inspect_err(|error| {
            kmsg::warn!("Failed to read service file {}: {error}", path.display());
        })
        .ok()
    else {
        return Ok(None);
    };
    let Some(svc) = toml::from_str::<Definition>(&content)
        .inspect_err(|error| {
            kmsg::warn!("Malformed service file {}: {error}", path.display());
        })
        .ok()
    else {
        return Ok(None);
    };
    if let Err(error) = validate(&svc, caps) {
        kmsg::error!("Refusing service {}: {error:#}", svc.name);
        return Ok(None);
    }
    socket_spec::validate(&svc.name, &svc.socket)
        .with_context(|| format!("Invalid socket declaration in service `{}`", svc.name))?;

    Ok(Some(svc))
}

fn validate(service: &Definition, caps: probe::Capabilities) -> Result<()> {
    let sandbox = service
        .sandbox
        .as_ref()
        .context("missing [sandbox] table")?;
    let policy = sandbox.policy().context("invalid [sandbox] table")?;
    policy
        .resolve(&caps)
        .context("[sandbox] policy cannot be honoured on this machine")?;

    Ok(())
}

/// Substitutes `$VAR` patterns in `text` using `env`.
pub(crate) fn substitute_vars(text: &str, env: &HashMap<String, String>) -> String {
    let mut result = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();

    while let Some(ch) = chars.next() {
        match ch {
            '$' => append_variable(&mut chars, env, &mut result),
            plain => result.push(plain),
        }
    }

    result
}

fn append_variable(
    chars: &mut Peekable<core::str::Chars<'_>>,
    env: &HashMap<String, String>,
    result: &mut String,
) {
    let mut name = String::new();
    while let Some(&ch) = chars.peek()
        && (ch.is_ascii_alphanumeric() || ch == '_')
    {
        name.push(ch);
        chars.next();
    }

    if let Some(value) = env.get(name.as_str()) {
        result.push_str(value);
        return;
    }
    result.push('$');
    result.push_str(&name);
}

fn detect_cycles(index: &HashMap<String, &Definition>) -> Result<()> {
    let mut visited: HashSet<&str> = HashSet::new();
    let mut stack: Vec<&str> = Vec::new();
    let mut names: Vec<&str> = index.keys().map(String::as_str).collect();
    names.sort_unstable();

    for name in names {
        if !visited.contains(name) {
            dfs_cycle(name, index, &mut visited, &mut stack)?;
        }
    }

    Ok(())
}

fn dfs_cycle<'a>(
    name: &'a str,
    index: &'a HashMap<String, &'a Definition>,
    visited: &mut HashSet<&'a str>,
    stack: &mut Vec<&'a str>,
) -> Result<()> {
    if stack.contains(&name) {
        bail!(
            "Dependency cycle detected: {} -> {}",
            stack.join(" -> "),
            name
        );
    }
    if visited.contains(name) {
        return Ok(());
    }
    stack.push(name);
    if let Some(svc) = index.get(name) {
        for dep in &svc.depends_on {
            dfs_cycle(dep.as_str(), index, visited, stack)?;
        }
    }
    stack.pop();
    visited.insert(name);

    Ok(())
}

/// Applies env var substitution to all services and validates the dependency graph.
pub(crate) fn prepare(
    defs: Vec<Definition>,
    env: &HashMap<String, String>,
) -> Result<Vec<Definition>> {
    let index: HashMap<String, &Definition> =
        defs.iter().map(|svc| (svc.name.clone(), svc)).collect();

    detect_cycles(&index)?;

    defs.into_iter()
        .map(|svc| {
            Ok(Definition {
                name: svc.name,
                command: substitute_vars(&svc.command, env),
                depends_on: svc.depends_on,
                sandbox: svc.sandbox,
                socket: svc.socket,
            })
        })
        .collect()
}

/// Convenience entry-point: scans all service files and prepares them.
pub(crate) fn load(env: &HashMap<String, String>) -> Result<Loaded> {
    let caps = probe::current();
    let defs =
        scan_services(Path::new(SERVICES_DIR), caps).context("Failed to scan service files")?;
    let prepared = prepare(defs, env)?;

    let mut services = Vec::with_capacity(prepared.len());
    let mut sandboxes = HashMap::with_capacity(prepared.len());
    let mut sockets = HashMap::with_capacity(prepared.len());
    for definition in prepared {
        if let Some(sandbox) = definition.sandbox {
            sandboxes.insert(definition.name.clone(), sandbox);
        }
        sockets.insert(definition.name.clone(), definition.socket);
        services.push(granola_supervisor::service::Service {
            name: definition.name,
            command: definition.command,
            depends_on: definition.depends_on,
        });
    }

    Ok(Loaded {
        services,
        sandboxes,
        sockets,
    })
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use sandbox::cgroup;

    use super::*;

    const UNSANDBOXED: &str = r#"
[sandbox]
profile = "none"
"#;

    fn env() -> HashMap<String, String> {
        let mut vars = HashMap::new();
        vars.insert("LOG_LEVEL".to_owned(), "debug".to_owned());
        vars.insert("MODE".to_owned(), "normal".to_owned());
        vars
    }

    #[test]
    fn substitute_known_var() {
        // ARRANGE
        let vars = env();

        // ACT
        let result = substitute_vars("--log-level $LOG_LEVEL", &vars);

        // ASSERT
        assert_eq!(result, "--log-level debug");
    }

    #[test]
    fn substitute_unknown_var_preserved() {
        // ARRANGE
        let vars = env();

        // ACT
        let result = substitute_vars("$UNKNOWN", &vars);

        // ASSERT
        assert_eq!(result, "$UNKNOWN");
    }

    #[test]
    fn substitute_multiple_vars() {
        // ARRANGE
        let vars = env();

        // ACT
        let result = substitute_vars("/sbin/apid --log-level $LOG_LEVEL --mode $MODE", &vars);

        // ASSERT
        assert_eq!(result, "/sbin/apid --log-level debug --mode normal");
    }

    fn make_svc(name: &str, cmd: &str, deps: &[&str]) -> Definition {
        Definition {
            name: name.to_owned(),
            command: cmd.to_owned(),
            depends_on: deps.iter().copied().map(str::to_owned).collect(),
            sandbox: None,
            socket: Vec::new(),
        }
    }

    fn caps() -> probe::Capabilities {
        probe::Capabilities::empty()
    }

    #[test]
    fn prepare_applies_var_substitution() {
        // ARRANGE
        let defs = vec![make_svc("apid", "/sbin/apid --log-level $LOG_LEVEL", &[])];
        let vars = env();

        // ACT
        let svcs = prepare(defs, &vars).unwrap();

        // ASSERT
        assert_eq!(
            svcs.first().map(|svc| svc.command.as_str()),
            Some("/sbin/apid --log-level debug")
        );
    }

    #[test]
    fn prepare_returns_all_services() {
        // ARRANGE
        let defs = vec![
            make_svc("a", "/bin/a", &[]),
            make_svc("b", "/bin/b", &["a"]),
            make_svc("c", "/bin/c", &[]),
        ];
        let vars = HashMap::new();

        // ACT
        let svcs = prepare(defs, &vars).unwrap();

        // ASSERT
        let mut names: Vec<_> = svcs.iter().map(|svc| svc.name.as_str()).collect();
        names.sort_unstable();
        assert_eq!(names, vec!["a", "b", "c"]);
    }

    #[test]
    fn prepare_detects_cycle() {
        // ARRANGE
        let defs = vec![
            make_svc("a", "/bin/a", &["b"]),
            make_svc("b", "/bin/b", &["a"]),
        ];
        let vars = HashMap::new();

        // ACT
        let error = prepare(defs, &vars).expect_err("cycle should be detected");

        // ASSERT
        assert!(
            error.to_string().contains("Dependency cycle detected"),
            "unexpected error: {error}"
        );
    }

    #[test]
    fn scan_services_reads_files() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let content = format!(
            r#"name = "testsvc"
command = "/bin/test"
depends_on = []
{UNSANDBOXED}"#
        );
        std::fs::write(dir.path().join("testsvc.service"), content).unwrap();
        std::fs::write(dir.path().join("ignored.txt"), "noise").unwrap();

        // ACT
        let svcs = scan_services(dir.path(), caps()).unwrap();

        // ASSERT
        assert_eq!(svcs.len(), 1);
        assert_eq!(svcs.first().map(|svc| svc.name.as_str()), Some("testsvc"));
    }

    #[test]
    fn scan_services_skips_malformed_file() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let valid = format!(
            r#"name = "good"
command = "/bin/good"
depends_on = []
{UNSANDBOXED}"#
        );
        std::fs::write(dir.path().join("good.service"), valid).unwrap();
        std::fs::write(dir.path().join("bad.service"), "not valid ][[[").unwrap();

        // ACT
        let svcs = scan_services(dir.path(), caps()).unwrap();

        // ASSERT
        assert_eq!(svcs.len(), 1);
        assert_eq!(svcs.first().map(|svc| svc.name.as_str()), Some("good"));
    }

    #[test]
    fn scan_services_skips_service_without_sandbox_table() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let bare = r#"name = "bare"
command = "/bin/bare"
depends_on = []
"#;
        std::fs::write(dir.path().join("bare.service"), bare).unwrap();

        // ACT
        let svcs = scan_services(dir.path(), caps()).unwrap();

        // ASSERT
        assert!(svcs.is_empty(), "an unsandboxed service must be refused");
    }

    #[test]
    fn unknown_capability_name_is_refused() {
        // ARRANGE
        let typo = r#"name = "typo"
command = "/bin/typo"
depends_on = []

[sandbox]
profile = "strict"
capabilities = ["chown", "chownn"]
"#;
        let service = toml::from_str::<Definition>(typo).unwrap();
        let caps = probe::Capabilities::CAPSET.insert(probe::Capabilities::CAP_BOUNDING);

        // ACT
        let error = format!("{:#}", validate(&service, caps).unwrap_err());

        // ASSERT
        assert!(
            error.contains("unknown capability: chownn"),
            "expected the offending name in {error:?}"
        );
    }

    fn service_paths(root: &Path) -> Vec<PathBuf> {
        let dirs = std::fs::read_dir(root)
            .unwrap()
            .map(|entry| entry.unwrap().path());
        dirs.flat_map(|dir| std::fs::read_dir(dir).unwrap())
            .map(|file| file.unwrap().path())
            .filter(|path| path.extension().and_then(|ext| ext.to_str()) == Some("service"))
            .collect()
    }

    fn assert_sandboxed(path: &Path) {
        let content = std::fs::read_to_string(path).unwrap();
        let service = toml::from_str::<Definition>(&content).unwrap();
        let sandbox = service
            .sandbox
            .as_ref()
            .unwrap_or_else(|| panic!("{} has no [sandbox] table", path.display()));
        sandbox
            .policy()
            .unwrap_or_else(|error| panic!("{}: {error:#}", path.display()));
        let limits = sandbox
            .cgroup_limits()
            .unwrap_or_else(|error| panic!("{}: {error:#}", path.display()));
        assert_eq!(
            limits,
            cgroup::Limits::new().pids_max(512),
            "{} must keep its shipped cgroup limits",
            path.display()
        );
    }

    #[test]
    fn every_shipped_service_declares_a_sandbox_table() {
        // ARRANGE
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../services");

        // ACT
        let paths = service_paths(&root);
        for path in &paths {
            assert_sandboxed(path);
        }

        // ASSERT
        assert_eq!(paths.len(), 7, "expected seven shipped service files");
    }

    #[test]
    fn scan_services_rejects_socket_declaration_with_invalid_path() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        let content = format!(
            r#"name = "badsock"
command = "/bin/badsock"
depends_on = []
{UNSANDBOXED}
[[socket]]
name = "api"
path = "relative.sock"
"#
        );
        std::fs::write(dir.path().join("badsock.service"), content).unwrap();

        // ACT
        let error = scan_services(dir.path(), caps()).unwrap_err();

        // ASSERT
        assert!(
            format!("{error:#}").contains("absolute"),
            "unexpected error: {error:#}"
        );
    }

    #[test]
    fn scan_services_rejects_duplicate_socket_path_across_services() {
        // ARRANGE
        let dir = tempfile::tempdir().unwrap();
        for name in ["first", "second"] {
            let content = format!(
                r#"name = "{name}"
command = "/bin/{name}"
depends_on = []
{UNSANDBOXED}
[[socket]]
name = "api"
path = "/run/services/shared.sock"
"#
            );
            std::fs::write(dir.path().join(format!("{name}.service")), content).unwrap();
        }

        // ACT
        let error = scan_services(dir.path(), caps()).unwrap_err();

        // ASSERT
        let message = format!("{error:#}");
        assert!(
            message.contains("first"),
            "missing first service: {message}"
        );
        assert!(
            message.contains("second"),
            "missing second service: {message}"
        );
    }

    #[test]
    fn shipped_socket_declarations_are_limited_to_provisiond_and_workloadd() {
        // ARRANGE
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../services");

        // ACT
        let mut declared: Vec<_> = service_paths(&root)
            .into_iter()
            .filter_map(|path| {
                let content = std::fs::read_to_string(&path).unwrap();
                let service = toml::from_str::<Definition>(&content).unwrap();
                socket_spec::validate(&service.name, &service.socket).unwrap();
                (!service.socket.is_empty()).then_some((service.name, service.socket))
            })
            .collect();
        declared.sort_by(|left, right| left.0.cmp(&right.0));

        // ASSERT
        assert_eq!(declared.len(), 2);
        assert_eq!(declared[0].0, "provisiond");
        assert_eq!(declared[0].1.len(), 1);
        assert_eq!(declared[0].1[0].name, "api");
        assert_eq!(
            declared[0].1[0].path,
            PathBuf::from("/run/services/provisiond.sock")
        );
        assert_eq!(declared[1].0, "workloadd");
        assert_eq!(declared[1].1.len(), 1);
        assert_eq!(declared[1].1[0].name, "api");
        assert_eq!(
            declared[1].1[0].path,
            PathBuf::from("/run/services/workloadd.sock")
        );
    }

    #[test]
    fn substitute_vars_skips_malformed_variable_at_end() {
        // ARRANGE
        let vars = env();

        // ACT
        let result = substitute_vars("trailing $", &vars);

        // ASSERT
        assert_eq!(result, "trailing $");
    }

    #[test]
    fn substitute_vars_handles_multi_byte_characters() {
        // ARRANGE
        let vars = env();

        // ACT
        let result = substitute_vars("héllo $LOG_LEVEL wörld", &vars);

        // ASSERT
        assert_eq!(result, "héllo debug wörld");
    }

    #[test]
    fn substitute_vars_preserves_unknown_var_between_multi_byte_characters() {
        // ARRANGE
        let vars = HashMap::new();

        // ACT
        let result = substitute_vars("héllo $LOG_LEVEL wörld", &vars);

        // ASSERT
        assert_eq!(result, "héllo $LOG_LEVEL wörld");
    }
}
