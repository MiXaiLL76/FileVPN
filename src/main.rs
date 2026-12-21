mod config;
mod dashboard;

use std::error::Error;
use std::io;
use std::path::Path;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Args, Parser, Subcommand};
use config::{ClientOptions, ServerOptions, TerminalMode};
use filevpn::{monitor::Monitor, protocol::ClientId, tunnel};

#[derive(Parser)]
#[command(version, about = "FileVPN TCP tunnel")]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Open TCP connections for clients through shared storage
    Server {
        /// Read settings from a TOML or YAML file
        #[arg(long)]
        config: Option<PathBuf>,
        #[command(flatten)]
        terminal: TerminalFlags,
        #[command(flatten)]
        options: ServerOptions,
    },
    /// Listen for HTTP CONNECT and optionally SOCKS5 CONNECT on loopback
    Client {
        /// Read settings from a TOML or YAML file
        #[arg(long)]
        config: Option<PathBuf>,
        #[command(flatten)]
        terminal: TerminalFlags,
        #[command(flatten)]
        options: ClientOptions,
    },
    /// Validate a client or server configuration and storage access
    Check {
        /// Read settings from a TOML or YAML file
        #[arg(long)]
        config: PathBuf,
        /// Validate the configuration without contacting storage
        #[arg(long)]
        offline: bool,
    },
}

#[derive(Args)]
struct TerminalFlags {
    /// Print log lines instead of the interactive dashboard
    #[arg(long, conflicts_with = "tui")]
    cli: bool,
    #[arg(long, hide = true)]
    tui: bool,
}

impl TerminalFlags {
    fn dashboard(&self, configured: TerminalMode) -> bool {
        if self.cli {
            return false;
        }
        if self.tui {
            return true;
        }
        match configured {
            TerminalMode::Auto => dashboard::is_interactive(),
            TerminalMode::Tui => true,
            TerminalMode::Cli => false,
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    match run(Cli::parse()).await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("filevpn: {error}");
            ExitCode::FAILURE
        }
    }
}

async fn run(cli: Cli) -> Result<(), Box<dyn Error>> {
    match cli.command {
        Command::Server {
            config,
            options,
            terminal,
        } => {
            let config_path = config.as_deref();
            let config = options.resolve(config_path)?;
            let tui = terminal.dashboard(config.terminal);
            let monitor = open_monitor(&config.log_file, tui)?;
            if let Some(directory) = &config.directory {
                monitor.log(format_args!(
                    "filevpn: server shared directory {}",
                    std::path::absolute(directory)?.display()
                ));
            }
            let clients: Vec<_> = config.client_ids.into_iter().map(ClientId).collect();
            let storage = config
                .transport
                .build(config.directory, config_path)
                .await?;
            let targets = (!config.allow_all_targets).then_some(config.allow_targets.as_slice());
            let title = format!("SERVER  ·  {} authorized clients", clients.len());
            let service = tunnel::serve_monitored_with_proxy(
                storage,
                &clients,
                targets,
                monitor.clone(),
                config.idle_timeout,
                config.use_system_proxy,
            );
            run_endpoint(tui, &title, &monitor, service).await
        }
        Command::Client {
            config,
            options,
            terminal,
        } => {
            let config::ClientSettings {
                terminal: configured_terminal,
                directory,
                log_file,
                transport,
                client_id,
                generated_id,
                listen,
                socks5_listen,
                forward,
                tunnel_targets,
                idle_timeout,
            } = options.resolve(config.as_deref())?;
            let tui = terminal.dashboard(configured_terminal);
            let monitor = open_monitor(&log_file, tui)?;
            if generated_id {
                monitor.log(format_args!(
                    "filevpn: saved client_id {client_id} to {}; authorize this ID on the server",
                    config
                        .as_deref()
                        .expect("client ID requires a config file")
                        .display()
                ));
            }
            validate_listeners(listen, socks5_listen, forward.as_ref())?;
            let listener = tokio::net::TcpListener::bind(listen).await?;
            let address = listener.local_addr()?;
            monitor.log(format_args!("CONNECT listening on {address}"));
            let socks = match socks5_listen {
                Some(address) => {
                    let listener = tokio::net::TcpListener::bind(address).await?;
                    monitor.log(format_args!(
                        "SOCKS5 listening on {}",
                        listener.local_addr()?
                    ));
                    Some(listener)
                }
                None => None,
            };
            let storage = transport.build(directory, config.as_deref()).await?;
            let forward = match forward {
                Some(forward) => {
                    let listener = tokio::net::TcpListener::bind(forward.listen).await?;
                    monitor.log(format_args!(
                        "TCP forward listening on {} to {}",
                        listener.local_addr()?,
                        forward.target
                    ));
                    Some((listener, forward.target))
                }
                None => None,
            };
            let title = format!("CLIENT  ·  {address}  ·  ID {client_id}");
            let service = tunnel::proxy_monitored_with_idle_timeout(
                storage,
                listener,
                socks,
                forward,
                ClientId(client_id),
                tunnel_targets,
                monitor.clone(),
                idle_timeout,
            );
            run_endpoint(tui, &title, &monitor, service).await
        }
        Command::Check { config, offline } => check_config(&config, offline).await,
    }
}

fn validate_listeners(
    listen: std::net::SocketAddr,
    socks5_listen: Option<std::net::SocketAddr>,
    forward: Option<&config::Forward>,
) -> io::Result<()> {
    let listeners = [
        ("listen", Some(listen)),
        ("socks5_listen", socks5_listen),
        ("forward.listen", forward.map(|forward| forward.listen)),
    ];
    for (index, (name, address)) in listeners.iter().enumerate() {
        let Some(address) = address else { continue };
        if !address.ip().is_loopback() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{name} must use a loopback address"),
            ));
        }
        if address.port() != 0
            && let Some((other, _)) = listeners[..index]
                .iter()
                .find(|(_, previous)| previous.as_ref() == Some(address))
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("{name} and {other} cannot both listen on {address}"),
            ));
        }
    }
    Ok(())
}

async fn check_config(path: &Path, offline: bool) -> Result<(), Box<dyn Error>> {
    use config::{ClientOptions, ConfigRole, ServerOptions, detect_role};

    let role = detect_role(path)?;
    println!("filevpn check: {} ({role})", path.display());
    match role {
        ConfigRole::Client => {
            let options: ClientOptions = config::load(path)?;
            let settings = options.resolve_for_check(Some(path))?;
            validate_listeners(
                settings.listen,
                settings.socks5_listen,
                settings.forward.as_ref(),
            )?;
            settings
                .transport
                .validate_static(settings.directory.as_deref())?;
            println!("config: ok");
            println!("client_id: {}", settings.client_id);
            println!("proxy: http://{}", settings.listen);
            if let Some(address) = settings.socks5_listen {
                println!("socks5: socks5h://{address}");
            }
            if let Some(forward) = &settings.forward {
                println!("forward: {} -> {}", forward.listen, forward.target);
            }
            if settings.tunnel_targets.is_empty() {
                println!("routing: tunnel all proxied connections (tunnel_targets is empty)");
            } else {
                println!(
                    "routing: tunnel {}; other destinations connect directly",
                    settings
                        .tunnel_targets
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            check_storage(settings.transport, settings.directory, path, offline).await?;
        }
        ConfigRole::Server => {
            let options: ServerOptions = config::load(path)?;
            let settings = options.resolve(Some(path))?;
            settings
                .transport
                .validate_static(settings.directory.as_deref())?;
            println!("config: ok");
            println!("clients: {} authorized", settings.client_ids.len());
            if settings.allow_all_targets {
                println!("policy: allow_all_targets (every destination is permitted)");
            } else {
                println!(
                    "policy: {} exact destination(s): {}",
                    settings.allow_targets.len(),
                    settings
                        .allow_targets
                        .iter()
                        .map(ToString::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            }
            check_storage(settings.transport, settings.directory, path, offline).await?;
        }
    }
    Ok(())
}

async fn check_storage(
    transport: config::TransportOptions,
    directory: Option<PathBuf>,
    config_path: &Path,
    offline: bool,
) -> Result<(), Box<dyn Error>> {
    if offline {
        println!(
            "storage: skipped (--offline; {})",
            transport.summary(directory.as_deref())
        );
        return Ok(());
    }
    let summary = transport.summary(directory.as_deref());
    let storage = transport
        .build(directory, Some(config_path))
        .await
        .map_err(|error| format!("storage access ({summary}): {error}"))?;
    storage
        .verify()
        .await
        .map_err(|error| format!("storage access ({summary}): {error}"))?;
    println!("storage: ok ({summary})");
    Ok(())
}

fn open_monitor(path: &Path, tui: bool) -> io::Result<Monitor> {
    Monitor::new(path, tui).map_err(|error| {
        io::Error::new(
            error.kind(),
            format!("cannot open log {}: {error}", path.display()),
        )
    })
}

async fn run_endpoint(
    tui: bool,
    title: &str,
    monitor: &Monitor,
    service: impl Future<Output = io::Result<()>>,
) -> Result<(), Box<dyn Error>> {
    let result = dashboard::run(tui, title, monitor, service).await;
    if let Err(error) = &result {
        monitor.log(format_args!("filevpn: endpoint stopped: {error}"));
    }
    result.map_err(Into::into)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use uuid::Uuid;

    #[test]
    fn client_persists_missing_id_in_yaml_and_toml() {
        let directory = std::env::temp_dir().join(Uuid::new_v4().to_string());
        std::fs::create_dir(&directory).unwrap();
        for (filename, input) in [
            (
                "client.yaml",
                "# Keep this comment\nlisten: \"127.0.0.1:8181\"\n",
            ),
            ("client.toml", "[transport]\nkind = \"file\"\n"),
        ] {
            let path = directory.join(filename);
            std::fs::write(&path, input).unwrap();
            let first = config::ClientOptions::default()
                .resolve(Some(&path))
                .unwrap();
            let second = config::ClientOptions::default()
                .resolve(Some(&path))
                .unwrap();
            assert_eq!(first.client_id, second.client_id);
            let saved = std::fs::read_to_string(path).unwrap();
            assert!(saved.contains(input));
            assert!(saved.contains(&first.client_id.to_string()));
        }
        std::fs::remove_dir_all(directory).unwrap();
    }

    #[test]
    fn client_cli_overrides_yaml_scalars_and_replaces_route_list() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/examples/shared-folder/client.yaml");
        let cli = Cli::try_parse_from([
            "filevpn",
            "client",
            "--config",
            path.to_str().unwrap(),
            "--listen",
            "127.0.0.1:8282",
            "--tunnel-target",
            "192.0.2.0/24",
        ])
        .unwrap();
        let Command::Client {
            config, options, ..
        } = cli.command
        else {
            panic!("expected client");
        };
        let settings = options.resolve(config.as_deref()).unwrap();
        assert_eq!(settings.listen.port(), 8282);
        assert!(settings.socks5_listen.is_none());
        assert_eq!(settings.directory.as_deref(), Some(Path::new("./mailbox")));
        assert!(
            matches!(settings.tunnel_targets.as_slice(), [filevpn::routing::TunnelRule::Network(net)] if net.prefix_len() == 24)
        );
    }

    #[test]
    fn server_loads_yaml_and_preserves_args_only_mode() {
        let path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("docs/examples/shared-folder/server.yaml");
        let cli =
            Cli::try_parse_from(["filevpn", "server", "--config", path.to_str().unwrap()]).unwrap();
        let Command::Server {
            config, options, ..
        } = cli.command
        else {
            panic!("expected server");
        };
        let settings = options.resolve(config.as_deref()).unwrap();
        assert!(settings.allow_all_targets);
        assert!(settings.allow_targets.is_empty());

        let client_id = settings.client_ids[0].to_string();
        let cli = Cli::try_parse_from([
            "filevpn",
            "server",
            "--directory",
            "mailbox",
            "--client-id",
            &client_id,
            "--allow-target",
            "127.0.0.1:9000",
            "--allow-target",
            "127.0.0.1:9001",
        ])
        .unwrap();
        let Command::Server {
            config, options, ..
        } = cli.command
        else {
            panic!("expected server");
        };
        let settings = options.resolve(config.as_deref()).unwrap();
        assert_eq!(settings.allow_targets.len(), 2);
    }
}
