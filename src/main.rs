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
