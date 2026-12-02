use anyhow::{Context, Result, anyhow};
use clap::{Parser, Subcommand};
use std::{
    io::{self, IsTerminal},
    path::PathBuf,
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
    if matches!(cli.command, Command::Version) {
        println!("{}", env!("CARGO_PKG_VERSION"));
        return Ok(());
    }
    let path = cli.config.or_else(default_config).ok_or_else(|| {
        anyhow!("cannot determine config path: set --config, KCONF_CONFIG, or HOME")
    })?;
    let mut config = Kubeconfig::load(&path)?;
    match cli.command {
        Command::Add { file, context_name } => {
            let incoming = Kubeconfig::load(&file)?;
            config
                .add(&incoming, context_name.as_deref())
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
}
