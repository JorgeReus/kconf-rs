use serde_yaml::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};
use tempfile::TempDir;

const FIXTURE: &str = r#"
apiVersion: v1
kind: Config
current-context: dev
clusters:
- name: cluster
  cluster:
    server: https://127.0.0.1
users:
- name: user
  user:
    token: test-token
contexts:
- name: dev
  context:
    cluster: cluster
    user: user
- name: qa
  context:
    cluster: cluster
    user: user
"#;

fn config_file(dir: &TempDir) -> std::path::PathBuf {
    let path = dir.path().join("config");
    fs::write(&path, FIXTURE).unwrap();
    path
}

fn kconf(config: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_kconf"))
        .arg("--config")
        .arg(config)
        .args(args)
        .output()
        .unwrap()
}

#[test]
fn ls_alias_marks_current_context() {
    let dir = TempDir::new().unwrap();
    let config = config_file(&dir);

    let output = kconf(&config, &["ls"]);

    assert!(output.status.success());
    assert_eq!(String::from_utf8(output.stdout).unwrap(), "* dev\n  qa\n");
}

#[test]
fn switch_alias_persists_selected_context() {
    let dir = TempDir::new().unwrap();
    let config = config_file(&dir);

    let output = kconf(&config, &["switch", "qa"]);

    assert!(output.status.success());
    let saved: Value = serde_yaml::from_slice(&fs::read(config).unwrap()).unwrap();
    assert_eq!(
        saved
            .as_mapping()
            .unwrap()
            .get(Value::String("current-context".into()))
            .and_then(Value::as_str),
        Some("qa")
    );
}

#[test]
fn kns_offline_sets_a_namespace_without_kubectl() {
    let dir = TempDir::new().unwrap();
    let config = config_file(&dir);

    let output = kconf(&config, &["kns", "--offline", "teleport-dev"]);

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let saved: Value = serde_yaml::from_slice(&fs::read(config).unwrap()).unwrap();
    let context = saved
        .as_mapping()
        .unwrap()
        .get(Value::String("contexts".into()))
        .and_then(Value::as_sequence)
        .unwrap()[0]
        .as_mapping()
        .unwrap()
        .get(Value::String("context".into()))
        .and_then(Value::as_mapping)
        .unwrap();
    assert_eq!(
        context
            .get(Value::String("namespace".into()))
            .and_then(Value::as_str),
        Some("teleport-dev")
    );
}

#[test]
fn add_imports_context_under_requested_name() {
    let dir = TempDir::new().unwrap();
    let config = config_file(&dir);
    let incoming = dir.path().join("incoming");
    fs::write(
        &incoming,
        r#"
apiVersion: v1
kind: Config
clusters:
- name: cluster-2
  cluster:
    server: https://127.0.0.2
users:
- name: user-2
  user:
    token: test-token-2
contexts:
- name: source
  context:
    cluster: cluster-2
    user: user-2
"#,
    )
    .unwrap();

    let output = kconf(
        &config,
        &[
            "add",
            incoming.to_str().unwrap(),
            "--context-name",
            "staging",
        ],
    );

    assert!(output.status.success());
    let saved: Value = serde_yaml::from_slice(&fs::read(config).unwrap()).unwrap();
    let contexts = saved
        .as_mapping()
        .unwrap()
        .get(Value::String("contexts".into()))
        .and_then(Value::as_sequence)
        .unwrap();
    assert!(contexts.iter().any(|context| {
        context
            .as_mapping()
            .unwrap()
            .get(Value::String("name".into()))
            .and_then(Value::as_str)
            == Some("staging")
    }));
}

#[test]
fn add_force_replaces_duplicate_imported_entries_and_keeps_current_context() {
    let dir = TempDir::new().unwrap();
    let config = config_file(&dir);
    let incoming = dir.path().join("incoming");
    fs::write(
        &incoming,
        r#"
apiVersion: v1
kind: Config
clusters:
- name: cluster
  cluster:
    server: https://127.0.0.2
- name: cluster-2
  cluster:
    server: https://127.0.0.3
users:
- name: user
  user:
    token: replacement-token
- name: user-2
  user:
    token: added-token
contexts:
- name: source
  context:
    cluster: cluster
    user: user
    namespace: imported
"#,
    )
    .unwrap();

    let output = kconf(
        &config,
        &[
            "add",
            incoming.to_str().unwrap(),
            "--context-name",
            "dev",
            "-f",
        ],
    );

    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let saved: Value = serde_yaml::from_slice(&fs::read(config).unwrap()).unwrap();
    let mapping = saved.as_mapping().unwrap();
    assert_eq!(
        mapping
            .get(Value::String("current-context".into()))
            .and_then(Value::as_str),
        Some("dev")
    );
    let clusters = mapping
        .get(Value::String("clusters".into()))
        .and_then(Value::as_sequence)
        .unwrap();
    let cluster = clusters
        .iter()
        .find(|item| {
            item.as_mapping()
                .unwrap()
                .get(Value::String("name".into()))
                .and_then(Value::as_str)
                == Some("cluster")
        })
        .unwrap()
        .as_mapping()
        .unwrap()
        .get(Value::String("cluster".into()))
        .unwrap()
        .as_mapping()
        .unwrap();
    assert_eq!(
        cluster
            .get(Value::String("server".into()))
            .and_then(Value::as_str),
        Some("https://127.0.0.2")
    );
    assert!(clusters.iter().any(|item| {
        item.as_mapping()
            .unwrap()
            .get(Value::String("name".into()))
            .and_then(Value::as_str)
            == Some("cluster-2")
    }));
    let users = mapping
        .get(Value::String("users".into()))
        .and_then(Value::as_sequence)
        .unwrap();
    assert!(users.iter().any(|item| {
        item.as_mapping()
            .unwrap()
            .get(Value::String("name".into()))
            .and_then(Value::as_str)
            == Some("user-2")
    }));
    let dev = mapping
        .get(Value::String("contexts".into()))
        .and_then(Value::as_sequence)
        .unwrap()
        .iter()
        .find(|item| {
            item.as_mapping()
                .unwrap()
                .get(Value::String("name".into()))
                .and_then(Value::as_str)
                == Some("dev")
        })
        .unwrap()
        .as_mapping()
        .unwrap()
        .get(Value::String("context".into()))
        .unwrap()
        .as_mapping()
        .unwrap();
    assert_eq!(
        dev.get(Value::String("namespace".into()))
            .and_then(Value::as_str),
        Some("imported")
    );
}

#[test]
fn add_without_force_rejects_duplicate_names_without_saving() {
    let dir = TempDir::new().unwrap();
    let config = config_file(&dir);
    let original = fs::read(&config).unwrap();
    let incoming = dir.path().join("incoming");
    fs::write(
        &incoming,
        r#"
apiVersion: v1
kind: Config
contexts:
- name: dev
  context:
    cluster: cluster
    user: user
"#,
    )
    .unwrap();

    let output = kconf(&config, &["add", incoming.to_str().unwrap()]);

    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("already exists"));
    assert_eq!(fs::read(config).unwrap(), original);
}

#[test]
fn rm_alias_removes_the_context_and_unsets_current_context() {
    let dir = TempDir::new().unwrap();
    let config = config_file(&dir);

    let output = kconf(&config, &["rm", "dev"]);

    assert!(output.status.success());
    let saved: Value = serde_yaml::from_slice(&fs::read(config).unwrap()).unwrap();
    let mapping = saved.as_mapping().unwrap();
    assert_eq!(
        mapping
            .get(Value::String("current-context".into()))
            .and_then(Value::as_str),
        Some("")
    );
    let contexts = mapping
        .get(Value::String("contexts".into()))
        .and_then(Value::as_sequence)
        .unwrap();
    assert_eq!(contexts.len(), 1);
    assert_eq!(
        contexts[0]
            .as_mapping()
            .unwrap()
            .get(Value::String("name".into()))
            .and_then(Value::as_str),
        Some("qa")
    );
}

#[test]
fn malformed_config_error_names_the_file_and_parse_step() {
    let dir = TempDir::new().unwrap();
    let config = dir.path().join("bad-config");
    fs::write(&config, "contexts: [\n").unwrap();

    let output = kconf(&config, &["list"]);

    assert!(!output.status.success());
    let stderr = String::from_utf8(output.stderr).unwrap();
    assert!(stderr.contains("parsing kubeconfig"));
    assert!(stderr.contains(config.to_str().unwrap()));
}
