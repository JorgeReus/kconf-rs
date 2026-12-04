use anyhow::{Context, Result, anyhow, bail};
use clap::{Parser, Subcommand};
use skim::{Skim, prelude::SkimOptionsBuilder};
use std::{
    io::{self, IsTerminal},
    path::{Path, PathBuf},
    process::Command as ProcessCommand,
};

mod kubeconfig;
use kubeconfig::Kubeconfig;

#[derive(Parser)]
#[command(
    name = "kconf",
    about = "Manage multiple Kubernetes kubeconfigs",
    version
)]
struct Cli {
    #[arg(
        long,
        global = true,
        env = "KCONF_CONFIG",
        value_name = "FILE",
        help = "Kubeconfig path [default: KUBECONFIG, then $HOME/.kube/config]"
    )]
    config: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    #[command(visible_alias = "a")]
    Add {
        file: PathBuf,
        #[arg(long)]
        context_name: Option<String>,
        #[arg(short, long, help = "Replace entries with matching names")]
        force: bool,
    },
    #[command(name = "remove", visible_aliases = ["rm", "delete"])]
    Remove {
        context: String,
    },
    #[command(name = "list", visible_alias = "ls")]
    List,
    #[command(visible_alias = "v")]
    View {
        context: String,
    },
    #[command(visible_aliases = ["switch", "s"])]
    Use {
        context: String,
        #[arg(short, long)]
        namespace: Option<String>,
    },
    #[command(name = "namespace", visible_alias = "ns")]
    Namespace {
        namespace: String,
    },
    #[command(name = "kx", about = "Interactively switch Kubernetes context")]
    Kx {
        query: Option<String>,
    },
    #[command(name = "kns", about = "Interactively switch Kubernetes namespace")]
    KnS {
        query: Option<String>,
        #[arg(
            long,
            help = "Set the namespace name directly without querying the API server"
        )]
        offline: bool,
    },
    #[command(visible_alias = "mv")]
    Rename {
        old_name: String,
        new_name: String,
    },
    #[command(visible_alias = "check")]
    Verify,
    Version,
}

fn main() {
    if let Err(err) = run(Cli::parse()) {
        eprintln!("kconf: {err:#}");
        std::process::exit(1);
    }
}

fn run(cli: Cli) -> Result<()> {
    run_with(cli, select, list_namespaces)
}

type Picker = fn(Vec<String>, Option<String>, &str, &str) -> Result<Option<String>>;

fn run_with(
    cli: Cli,
    picker: Picker,
    namespace_lister: fn(&Path) -> Result<Vec<String>>,
) -> Result<()> {
    if matches!(cli.command, Command::Version) {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let path = cli.config.or_else(default_config).ok_or_else(|| {
        anyhow!("cannot determine config path: set --config, KCONF_CONFIG, or HOME")
    })?;
    let mut config = Kubeconfig::load(&path)?;
    match cli.command {
        Command::Add {
            file,
            context_name,
            force,
        } => {
            let incoming = Kubeconfig::load(&file)?;
            config
                .add(&incoming, context_name.as_deref(), force)
                .with_context(|| format!("adding kubeconfig from {}", file.display()))?;
            config.save()?;
        }
        Command::Remove { context } => {
            config
                .remove_context(&context)
                .with_context(|| format!("removing context '{context}'"))?;
            config.save()?;
        }
        Command::List => {
            let current = config.current_context().unwrap_or("");
            let color = io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none();
            for name in config.context_names() {
                if name == current && color {
                    println!("\x1b[32m*\x1b[0m {name}");
                } else {
                    println!("{}{}", if name == current { "* " } else { "  " }, name);
                }
            }
        }
        Command::View { context } => {
            let value = config
                .view_context(&context)
                .with_context(|| format!("viewing context '{context}'"))?;
            serde_yaml::to_writer(io::stdout().lock(), &value)
                .with_context(|| format!("writing context '{context}' to stdout"))?;
        }
        Command::Use { context, namespace } => {
            config
                .switch_context(&context)
                .with_context(|| format!("switching to context '{context}'"))?;
            if let Some(ns) = namespace {
                config
                    .set_namespace(&context, &ns)
                    .with_context(|| format!("setting namespace '{ns}' on context '{context}'"))?;
            }
            config.save()?;
        }
        Command::Namespace { namespace } => {
            let context = config
                .current_context()
                .ok_or_else(|| anyhow!("no current context is set"))?
                .to_owned();
            config
                .set_namespace(&context, &namespace)
                .with_context(|| {
                    format!("setting namespace '{namespace}' on context '{context}'")
                })?;
            config.save()?;
        }
        Command::Kx { query } => {
            let selected = picker(
                config.context_names(),
                query,
                "context> ",
                "Select a context",
            )?;
            if let Some(context) = selected {
                config
                    .switch_context(&context)
                    .with_context(|| format!("switching to context '{context}'"))?;
                config.save()?;
            }
        }
        Command::KnS { query, offline } => {
            let context = config
                .current_context()
                .ok_or_else(|| anyhow!("no current context is set"))?
                .to_owned();
            let selected = if offline {
                Some(query.ok_or_else(|| {
                    anyhow!("kns --offline requires a namespace name, e.g. kconf kns my-namespace --offline")
                })?)
            } else {
                let namespaces = namespace_lister(&path)?;
                picker(
                    namespaces,
                    query,
                    "namespace> ",
                    &format!("Select a namespace for '{context}'"),
                )?
            };
            if let Some(namespace) = selected {
                config
                    .set_namespace(&context, &namespace)
                    .with_context(|| {
                        format!("setting namespace '{namespace}' on context '{context}'")
                    })?;
                config.save()?;
            }
        }
        Command::Rename { old_name, new_name } => {
            config
                .rename_context(&old_name, &new_name)
                .with_context(|| format!("renaming context '{old_name}' to '{new_name}'"))?;
            config.save()?;
        }
        Command::Verify => {
            config.verify().context("verifying kubeconfig")?;
            println!("kubeconfig is valid");
        }
        Command::Version => unreachable!(),
    }
    Ok(())
}

fn list_namespaces(path: &Path) -> Result<Vec<String>> {
    let output = ProcessCommand::new("kubectl")
        .arg("--kubeconfig")
        .arg(path)
        .args([
            "--request-timeout=5s",
            "get",
            "namespaces",
            "-o",
            "custom-columns=NAME:.metadata.name",
            "--no-headers",
        ])
        .output()
        .context("listing namespaces (kns requires kubectl)")?;
    if !output.status.success() {
        bail!(
            "kubectl could not list namespaces: {}. Check that the current context points to a running cluster",
            last_stderr_line(&String::from_utf8_lossy(&output.stderr))
        );
    }
    Ok(parse_namespaces(&output.stdout))
}

fn last_stderr_line(stderr: &str) -> &str {
    stderr
        .lines()
        .rev()
        .find(|line| !line.trim().is_empty())
        .unwrap_or("kubectl exited unsuccessfully")
        .trim()
}

fn parse_namespaces(output: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(output)
        .lines()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect()
}

fn select(
    items: Vec<String>,
    query: Option<String>,
    prompt: &str,
    header: &str,
) -> Result<Option<String>> {
    if items.is_empty() {
        bail!("no matching items available to select");
    }
    if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
        bail!("interactive selection requires a terminal");
    }
    let options = SkimOptionsBuilder::default()
        .height("50%")
        .prompt(prompt)
        .header(header)
        .query(query.unwrap_or_default())
        .build()
        .map_err(|err| anyhow!("configuring selector: {err}"))?;
    let output = Skim::run_items(options, items)
        .map_err(|err| anyhow!("running interactive selector: {err}"))?;
    if output.is_abort {
        return Ok(None);
    }
    Ok(output
        .selected_items
        .first()
        .map(|item| item.output().to_string()))
}

fn default_config() -> Option<PathBuf> {
    std::env::var_os("KUBECONFIG")
        .map(|p| {
            PathBuf::from(p)
                .to_string_lossy()
                .split(':')
                .next()
                .map(PathBuf::from)
                .unwrap_or_default()
        })
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".kube/config")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    const CONFIG: &str = r#"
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

    fn write_config(dir: &TempDir, name: &str, contents: &str) -> PathBuf {
        let path = dir.path().join(name);
        std::fs::write(&path, contents).unwrap();
        path
    }

    fn cli(path: &PathBuf, command: Command) -> Cli {
        Cli {
            config: Some(path.clone()),
            command,
        }
    }

    #[test]
    fn list_and_view_commands_succeed() -> Result<()> {
        let dir = TempDir::new()?;
        let path = write_config(&dir, "config", CONFIG);

        run(cli(&path, Command::List))?;
        run(cli(
            &path,
            Command::View {
                context: "dev".into(),
            },
        ))?;

        Ok(())
    }

    #[test]
    fn use_and_namespace_commands_persist_changes() -> Result<()> {
        let dir = TempDir::new()?;
        let path = write_config(&dir, "config", CONFIG);

        run(cli(
            &path,
            Command::Use {
                context: "qa".into(),
                namespace: Some("staging".into()),
            },
        ))?;
        run(cli(
            &path,
            Command::Namespace {
                namespace: "production".into(),
            },
        ))?;

        let config = Kubeconfig::load(path)?;
        assert_eq!(config.current_context(), Some("qa"));
        let view = config.view_context("qa")?;
        let context = view
            .as_mapping()
            .unwrap()
            .get(serde_yaml::Value::String("contexts".into()))
            .and_then(serde_yaml::Value::as_sequence)
            .unwrap()[0]
            .as_mapping()
            .unwrap()
            .get(serde_yaml::Value::String("context".into()))
            .and_then(serde_yaml::Value::as_mapping)
            .unwrap();
        assert_eq!(
            context
                .get(serde_yaml::Value::String("namespace".into()))
                .and_then(serde_yaml::Value::as_str),
            Some("production")
        );
        Ok(())
    }

    #[test]
    fn add_rename_remove_and_verify_commands_succeed() -> Result<()> {
        let dir = TempDir::new()?;
        let path = write_config(&dir, "config", CONFIG);
        let incoming = write_config(
            &dir,
            "incoming",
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
        );

        run(cli(
            &path,
            Command::Add {
                file: incoming,
                context_name: Some("staging".into()),
                force: false,
            },
        ))?;
        run(cli(
            &path,
            Command::Rename {
                old_name: "staging".into(),
                new_name: "stage".into(),
            },
        ))?;
        run(cli(&path, Command::Verify))?;
        run(cli(
            &path,
            Command::Remove {
                context: "stage".into(),
            },
        ))?;
        run(cli(&path, Command::Verify))?;

        assert_eq!(Kubeconfig::load(path)?.context_names(), ["dev", "qa"]);
        Ok(())
    }

    #[test]
    fn version_does_not_require_a_config_path() -> Result<()> {
        run(Cli {
            config: None,
            command: Command::Version,
        })
    }

    fn pick_qa(items: Vec<String>, _: Option<String>, _: &str, _: &str) -> Result<Option<String>> {
        assert!(items.iter().any(|item| item == "qa"));
        Ok(Some("qa".into()))
    }

    fn pick_production(
        items: Vec<String>,
        _: Option<String>,
        _: &str,
        _: &str,
    ) -> Result<Option<String>> {
        assert!(items.iter().any(|item| item == "production"));
        Ok(Some("production".into()))
    }

    fn cancel(_: Vec<String>, _: Option<String>, _: &str, _: &str) -> Result<Option<String>> {
        Ok(None)
    }

    fn fake_namespaces(_: &Path) -> Result<Vec<String>> {
        Ok(vec!["default".into(), "production".into()])
    }

    #[test]
    fn kx_persists_the_selected_context() -> Result<()> {
        let dir = TempDir::new()?;
        let path = write_config(&dir, "config", CONFIG);

        run_with(
            cli(&path, Command::Kx { query: None }),
            pick_qa,
            fake_namespaces,
        )?;

        assert_eq!(Kubeconfig::load(path)?.current_context(), Some("qa"));
        Ok(())
    }

    #[test]
    fn kns_persists_the_selected_namespace() -> Result<()> {
        let dir = TempDir::new()?;
        let path = write_config(&dir, "config", CONFIG);

        run_with(
            cli(
                &path,
                Command::KnS {
                    query: None,
                    offline: false,
                },
            ),
            pick_production,
            fake_namespaces,
        )?;

        let config = Kubeconfig::load(path)?;
        let view = config.view_context("dev")?;
        let context = view
            .as_mapping()
            .unwrap()
            .get(serde_yaml::Value::String("contexts".into()))
            .and_then(serde_yaml::Value::as_sequence)
            .unwrap()[0]
            .as_mapping()
            .unwrap()
            .get(serde_yaml::Value::String("context".into()))
            .and_then(serde_yaml::Value::as_mapping)
            .unwrap();
        assert_eq!(
            context
                .get(serde_yaml::Value::String("namespace".into()))
                .and_then(serde_yaml::Value::as_str),
            Some("production")
        );
        Ok(())
    }

    fn api_must_not_be_queried_offline(_: &Path) -> Result<Vec<String>> {
        bail!("offline mode queried the API server")
    }

    #[test]
    fn kns_offline_sets_the_explicit_namespace_without_api_access() -> Result<()> {
        let dir = TempDir::new()?;
        let path = write_config(&dir, "config", CONFIG);

        run_with(
            cli(
                &path,
                Command::KnS {
                    query: Some("teleport-dev".into()),
                    offline: true,
                },
            ),
            cancel,
            api_must_not_be_queried_offline,
        )?;

        let config = Kubeconfig::load(path)?;
        let view = config.view_context("dev")?;
        assert!(serde_yaml::to_string(&view)?.contains("namespace: teleport-dev"));
        Ok(())
    }

    #[test]
    fn kns_offline_requires_a_namespace_name() -> Result<()> {
        let dir = TempDir::new()?;
        let path = write_config(&dir, "config", CONFIG);

        let error = run_with(
            cli(
                &path,
                Command::KnS {
                    query: None,
                    offline: true,
                },
            ),
            cancel,
            api_must_not_be_queried_offline,
        )
        .unwrap_err();

        assert!(error.to_string().contains("requires a namespace name"));
        Ok(())
    }

    #[test]
    fn cancelling_a_picker_does_not_modify_the_kubeconfig() -> Result<()> {
        let dir = TempDir::new()?;
        let path = write_config(&dir, "config", CONFIG);

        run_with(
            cli(&path, Command::Kx { query: None }),
            cancel,
            fake_namespaces,
        )?;

        assert_eq!(Kubeconfig::load(path)?.current_context(), Some("dev"));
        Ok(())
    }

    #[test]
    fn namespace_output_is_trimmed_and_empty_lines_are_ignored() {
        assert_eq!(
            parse_namespaces(b"default\n\n production \n"),
            ["default", "production"]
        );
    }

    #[test]
    fn kubectl_failure_reports_its_final_error_line() {
        assert_eq!(
            last_stderr_line("warning 1\nwarning 2\nconnection refused\n"),
            "connection refused"
        );
        assert_eq!(last_stderr_line("\n "), "kubectl exited unsuccessfully");
    }

    #[test]
    fn selector_rejects_empty_items_and_non_interactive_output() {
        assert!(select(vec![], None, "", "").is_err());
        if !io::stdin().is_terminal() || !io::stdout().is_terminal() {
            assert!(select(vec!["dev".into()], None, "", "").is_err());
        }
    }
}
