use std::collections::HashMap;
use std::error::Error;
use std::fs;
use std::io;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::str::FromStr;

use aws_sdk_s3::config::Credentials;
use clap::{Args, ValueEnum};
use filevpn::Storage;
use filevpn::routing::TunnelRule;
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use uuid::Uuid;

#[derive(Clone, Copy, Deserialize, ValueEnum)]
#[serde(rename_all = "lowercase")]
enum TransportKind {
    File,
    S3,
    Webdav,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum TerminalMode {
    #[default]
    Auto,
    Tui,
    Cli,
}

#[derive(Args, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct TransportOptions {
    /// Storage backend [default: file]
    #[arg(long = "transport")]
    kind: Option<TransportKind>,
    /// S3-compatible endpoint or base WebDAV collection
    #[arg(long)]
    endpoint: Option<String>,
    /// Existing S3 bucket
    #[arg(long)]
    bucket: Option<String>,
    /// S3 signing region
    #[arg(long)]
    region: Option<String>,
    /// Shared namespace for the sessions [default: filevpn]
    #[arg(long)]
    prefix: Option<String>,
    /// S3 path-style addressing [default: true with a custom endpoint]
    #[arg(long, num_args = 0..=1, default_missing_value = "true")]
    path_style: Option<bool>,
    #[arg(skip)]
    access_key_id: Option<String>,
    #[arg(skip)]
    secret_access_key: Option<String>,
    #[arg(skip)]
    session_token: Option<String>,
    #[arg(skip)]
    username: Option<String>,
    #[arg(skip)]
    password: Option<String>,
}

impl TransportOptions {
    fn merge(self, file: Self) -> Self {
        Self {
            kind: self.kind.or(file.kind),
            endpoint: self.endpoint.or(file.endpoint),
            bucket: self.bucket.or(file.bucket),
            region: self.region.or(file.region),
            prefix: self.prefix.or(file.prefix),
            path_style: self.path_style.or(file.path_style),
            access_key_id: file.access_key_id,
            secret_access_key: file.secret_access_key,
            session_token: file.session_token,
            username: file.username,
            password: file.password,
        }
    }

    pub(crate) fn summary(&self, directory: Option<&Path>) -> String {
        let prefix = self.prefix.as_deref().unwrap_or("filevpn");
        match self.kind.unwrap_or(TransportKind::File) {
            TransportKind::File => match directory {
                Some(directory) => format!("file, directory {}", directory.display()),
                None => "file, directory not set".into(),
            },
            TransportKind::S3 => {
                let bucket = self.bucket.as_deref().unwrap_or("<missing>");
                let region = self.region.as_deref().unwrap_or("<AWS SDK chain>");
                let path_style = self.path_style.unwrap_or(self.endpoint.is_some());
                let endpoint = self
                    .endpoint
                    .as_deref()
                    .map(|_| ", custom endpoint configured")
                    .unwrap_or_default();
                format!(
                    "s3, bucket {bucket}, region {region}, prefix {prefix}, path_style {path_style}{endpoint}"
                )
            }
            TransportKind::Webdav => format!("webdav, custom endpoint configured, prefix {prefix}"),
        }
    }

    pub(crate) fn validate_static(&self, directory: Option<&Path>) -> Result<(), Box<dyn Error>> {
        let prefix = self.prefix.as_deref().unwrap_or("filevpn");
        if prefix.is_empty()
            || prefix.len() > 128
            || !prefix
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
        {
            return Err(
                "invalid transport prefix: use 1-128 ASCII letters, digits, hyphens, or underscores"
                    .into(),
            );
        }
        match self.kind.unwrap_or(TransportKind::File) {
            TransportKind::File => {
                if directory.is_none() {
                    return Err("file transport requires directory in the config".into());
                }
            }
            TransportKind::S3 => {
                if self.bucket.as_deref().is_none_or(str::is_empty) {
                    return Err("S3 transport requires transport.bucket in the config".into());
                }
                if let Some(endpoint) = &self.endpoint {
                    Storage::validate_endpoint(endpoint, false)
                        .map_err(|error| format!("invalid S3 transport.endpoint: {error}"))?;
                }
            }
            TransportKind::Webdav => {
                let endpoint = self
                    .endpoint
                    .as_deref()
                    .filter(|value| !value.is_empty())
                    .ok_or("WebDAV transport requires transport.endpoint in the config")?;
                Storage::validate_endpoint(endpoint, true)
                    .map_err(|error| format!("invalid WebDAV transport.endpoint: {error}"))?;
            }
        }
        Ok(())
    }

    pub(crate) async fn build(
        self,
        directory: Option<PathBuf>,
        config: Option<&Path>,
    ) -> Result<Storage, Box<dyn Error>> {
        let prefix = self.prefix.unwrap_or_else(|| "filevpn".into());
        match self.kind.unwrap_or(TransportKind::File) {
            TransportKind::File => {
                let directory = directory
                    .ok_or("file transport requires --directory or directory in the config")?;
                Ok(Storage::file(directory))
            }
            TransportKind::S3 => {
                let bucket = self
                    .bucket
                    .filter(|bucket| !bucket.is_empty())
                    .ok_or("S3 transport requires --bucket or transport.bucket in the config")?;
                let path_style = self.path_style.unwrap_or(self.endpoint.is_some());
                let credentials = s3_credentials(
                    self.access_key_id,
                    self.secret_access_key,
                    self.session_token,
                    config,
                )?;
                Ok(Storage::s3_with_credentials(
                    bucket,
                    prefix,
                    self.endpoint.as_deref(),
                    self.region,
                    path_style,
                    credentials,
                )
                .await?)
            }
            TransportKind::Webdav => {
                let endpoint = self.endpoint.ok_or(
                    "WebDAV transport requires --endpoint or transport.endpoint in the config",
                )?;
                let credentials = webdav_credentials(self.username, self.password, config)?;
                Ok(Storage::webdav(&endpoint, &prefix, credentials).await?)
            }
        }
    }
}

fn s3_credentials(
    access_key_id: Option<String>,
    secret_access_key: Option<String>,
    session_token: Option<String>,
    config: Option<&Path>,
) -> Result<Option<Credentials>, Box<dyn Error>> {
    if let Some(credentials) = credential_pair(
        access_key_id,
        secret_access_key,
        session_token,
        "transport config",
    )? {
        return Ok(Some(credentials));
    }
    if let Some(credentials) =
        credential_variables(|key| std::env::var(key).ok(), "process environment")?
    {
        return Ok(Some(credentials));
    }
    let values = read_dotenv(config)?;
    credential_variables(|key| values.get(key).cloned(), ".env")
}

fn webdav_credentials(
    username: Option<String>,
    password: Option<String>,
    config: Option<&Path>,
) -> Result<Option<(String, String)>, Box<dyn Error>> {
    if let Some(pair) = webdav_pair(
        username,
        password,
        "transport config",
        "username and password",
    )? {
        return Ok(Some(pair));
    }
    if let Some(pair) = webdav_variables(|key| std::env::var(key).ok(), "process environment")? {
        return Ok(Some(pair));
    }
    let values = read_dotenv(config)?;
    webdav_variables(|key| values.get(key).cloned(), ".env")
}

fn webdav_variables(
    read: impl Fn(&str) -> Option<String>,
    source: &str,
) -> Result<Option<(String, String)>, Box<dyn Error>> {
    let canonical = webdav_pair(
        read("FILEVPN_WEBDAV_USER"),
        read("FILEVPN_WEBDAV_PASSWORD"),
        source,
        "FILEVPN_WEBDAV_USER and FILEVPN_WEBDAV_PASSWORD",
    )?;
    if canonical.is_some() {
        return Ok(canonical);
    }
    webdav_pair(
        read("WEBDAV_USER"),
        read("WEBDAV_PASSWORD"),
        source,
        "WEBDAV_USER and WEBDAV_PASSWORD",
    )
}

fn webdav_pair(
    username: Option<String>,
    password: Option<String>,
    source: &str,
    fields: &str,
) -> Result<Option<(String, String)>, Box<dyn Error>> {
    match (username, password) {
        (None, None) => Ok(None),
        (Some(username), Some(password)) if !username.is_empty() && !password.is_empty() => {
            Ok(Some((username, password)))
        }
        _ => Err(format!("incomplete WebDAV credentials in {source}: supply both {fields}").into()),
    }
}

fn read_dotenv(config: Option<&Path>) -> Result<HashMap<String, String>, Box<dyn Error>> {
    let path = config
        .and_then(Path::parent)
        .unwrap_or_else(|| Path::new("."))
        .join(".env");
    let Some((path, file)) = open_dotenv(&path)? else {
        return Ok(HashMap::new());
    };
    dotenvy::from_read_iter(file)
        .collect::<Result<_, _>>()
        .map_err(|_| format!("invalid .env syntax in {}", path.display()).into())
}

fn open_dotenv(path: &Path) -> io::Result<Option<(PathBuf, fs::File)>> {
    for candidate in [path, Path::new(".env")] {
        match fs::File::open(candidate) {
            Ok(file) => return Ok(Some((candidate.to_owned(), file))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => {
                return Err(io::Error::new(
                    error.kind(),
                    format!("cannot read {}: {error}", candidate.display()),
                ));
            }
        }
    }
    Ok(None)
}

fn credential_variables(
    read: impl Fn(&str) -> Option<String>,
    source: &'static str,
) -> Result<Option<Credentials>, Box<dyn Error>> {
    let aws = credential_pair(
        read("AWS_ACCESS_KEY_ID"),
        read("AWS_SECRET_ACCESS_KEY"),
        read("AWS_SESSION_TOKEN"),
        source,
    )?;
    if aws.is_some() {
        return Ok(aws);
    }
    credential_pair(
        read("RUSTFS_ACCESS_KEY"),
        read("RUSTFS_SECRET_KEY"),
        None,
        source,
    )
}

fn credential_pair(
    access: Option<String>,
    secret: Option<String>,
    token: Option<String>,
    source: &'static str,
) -> Result<Option<Credentials>, Box<dyn Error>> {
    match (access, secret, token) {
        (None, None, None) => Ok(None),
        (Some(access), Some(secret), token) if !access.is_empty() && !secret.is_empty()
            && token.as_ref().is_none_or(|token| !token.is_empty()) =>
        {
            Ok(Some(Credentials::new(access, secret, token, None, source)))
        }
        _ => Err(format!("incomplete S3 credentials in {source}: supply both access and secret keys, and a non-empty session token if configured").into()),
    }
}

#[derive(Args, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ServerOptions {
    #[command(flatten)]
    #[serde(skip)]
    transport: TransportOptions,
    #[arg(skip)]
    #[serde(rename = "transport")]
    file_transport: TransportOptions,
    #[arg(long)]
    pub(crate) directory: Option<PathBuf>,
    /// Append logs to this file (default: server.logs)
    #[arg(long)]
    log_file: Option<PathBuf>,
    #[arg(skip)]
    terminal: TerminalMode,
    /// Allow this client UUID; repeat to allow multiple clients
    #[arg(long)]
    #[serde(rename = "client_ids")]
    pub(crate) client_id: Vec<Uuid>,
    #[arg(skip)]
    #[serde(rename = "client_id")]
    legacy_client_id: Option<Uuid>,
    /// Allow this exact IP and port; repeat to allow multiple targets
    #[arg(long)]
    #[serde(rename = "allow_targets")]
    pub(crate) allow_target: Vec<SocketAddr>,
    /// Allow configured clients to connect to any TCP destination
    #[arg(long, conflicts_with = "allow_target")]
    allow_all_targets: bool,
    /// Route server destination connections using HTTP_PROXY, HTTPS_PROXY and NO_PROXY
    #[arg(long, num_args = 0..=1, require_equals = true, default_missing_value = "true")]
    use_system_proxy: Option<bool>,
    /// Close an idle tunnel after this many seconds [default: 300]
    #[arg(long)]
    pub(crate) idle_timeout_secs: Option<u64>,
}

impl ServerOptions {
    pub(crate) fn resolve(self, config: Option<&Path>) -> Result<ServerSettings, Box<dyn Error>> {
        let file: Self = load_optional(config)?;
        let (allow_all_targets, allow_targets) =
            if self.allow_all_targets || !self.allow_target.is_empty() {
                (self.allow_all_targets, self.allow_target)
            } else {
                (file.allow_all_targets, file.allow_target)
            };
        if allow_all_targets && !allow_targets.is_empty() {
            return Err("choose either allow_all_targets or allow_targets".into());
        }
        if !allow_all_targets && allow_targets.is_empty() {
            return Err(
                "specify at least one --allow-target or set allow_targets in the config".into(),
            );
        }
        let mut file_client_ids = file.client_id;
        if let Some(id) = file.legacy_client_id {
            file_client_ids.push(id);
        }
        let client_ids = prefer_cli_list(self.client_id, file_client_ids);
        if client_ids.is_empty() {
            return Err("specify at least one --client-id or set client_ids in the config".into());
        }
        let idle_timeout_secs = self
            .idle_timeout_secs
            .or(file.idle_timeout_secs)
            .unwrap_or(filevpn::tunnel::DEFAULT_IDLE_TIMEOUT_SECS);
        if idle_timeout_secs == 0 {
            return Err("idle_timeout_secs must be greater than zero".into());
        }
        Ok(ServerSettings {
            idle_timeout: std::time::Duration::from_secs(idle_timeout_secs),
            terminal: file.terminal,
            directory: self.directory.or(file.directory),
            log_file: self
                .log_file
                .or(file.log_file)
                .unwrap_or_else(|| "server.logs".into()),
            transport: self.transport.merge(file.file_transport),
            client_ids,
            allow_targets,
            allow_all_targets,
            use_system_proxy: self
                .use_system_proxy
                .or(file.use_system_proxy)
                .unwrap_or_default(),
        })
    }
}

pub(crate) struct ServerSettings {
    pub(crate) terminal: TerminalMode,
    pub(crate) directory: Option<PathBuf>,
    pub(crate) log_file: PathBuf,
    pub(crate) transport: TransportOptions,
    pub(crate) client_ids: Vec<Uuid>,
    pub(crate) allow_targets: Vec<SocketAddr>,
    pub(crate) allow_all_targets: bool,
    pub(crate) use_system_proxy: bool,
    pub(crate) idle_timeout: std::time::Duration,
}

#[derive(Args, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct ClientOptions {
    #[command(flatten)]
    #[serde(skip)]
    transport: TransportOptions,
    #[arg(skip)]
    #[serde(rename = "transport")]
    file_transport: TransportOptions,
    #[arg(long)]
    pub(crate) directory: Option<PathBuf>,
    /// Append logs to this file (default: client.logs)
    #[arg(long)]
    log_file: Option<PathBuf>,
    #[arg(skip)]
    terminal: TerminalMode,
    #[arg(long)]
    pub(crate) client_id: Option<Uuid>,
    /// Local HTTP proxy listener [default: 127.0.0.1:8080]
    #[arg(long)]
    pub(crate) listen: Option<SocketAddr>,
    /// Optional local SOCKS5 listener
    #[arg(long)]
    pub(crate) socks5_listen: Option<SocketAddr>,
    /// Forward a local TCP port through the tunnel (LISTEN=TARGET)
    #[arg(long)]
    forward: Option<Forward>,
    /// Route this IP, DNS name, *.domain or CIDR through FileVPN; repeat for more entries
    #[arg(long)]
    #[serde(rename = "tunnel_targets", deserialize_with = "deserialize_rules")]
    pub(crate) tunnel_target: Vec<TunnelRule>,
    /// Close an idle tunnel after this many seconds [default: 300]
    #[arg(long)]
    pub(crate) idle_timeout_secs: Option<u64>,
}

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Forward {
    pub(crate) listen: SocketAddr,
    pub(crate) target: SocketAddr,
}

impl FromStr for Forward {
    type Err = &'static str;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        let (listen, target) = value.split_once('=').ok_or("expected LISTEN=TARGET")?;
        Ok(Self {
            listen: listen
                .parse()
                .map_err(|_| "invalid forward listen address")?,
            target: target
                .parse()
                .map_err(|_| "invalid forward target address")?,
        })
    }
}

impl ClientOptions {
    pub(crate) fn resolve(self, config: Option<&Path>) -> Result<ClientSettings, Box<dyn Error>> {
        self.resolve_inner(config, true)
    }

    pub(crate) fn resolve_for_check(
        self,
        config: Option<&Path>,
    ) -> Result<ClientSettings, Box<dyn Error>> {
        self.resolve_inner(config, false)
    }

    fn resolve_inner(
        self,
        config: Option<&Path>,
        persist_id: bool,
    ) -> Result<ClientSettings, Box<dyn Error>> {
        let file: Self = load_optional(config)?;
        let (client_id, generated_id) = match self.client_id.or(file.client_id) {
            Some(id) => (id, false),
            None if persist_id => {
                let path = config.ok_or("specify --client-id or pass a config file")?;
                (persist_client_id(path)?, true)
            }
            None => {
                return Err(
                    "client_id is missing: add a UUID to the config or let filevpn client generate one"
                        .into(),
                );
            }
        };
        let idle_timeout_secs = self
            .idle_timeout_secs
            .or(file.idle_timeout_secs)
            .unwrap_or(filevpn::tunnel::DEFAULT_IDLE_TIMEOUT_SECS);
        if idle_timeout_secs == 0 {
            return Err("idle_timeout_secs must be greater than zero".into());
        }
        Ok(ClientSettings {
            idle_timeout: std::time::Duration::from_secs(idle_timeout_secs),
            terminal: file.terminal,
            directory: self.directory.or(file.directory),
            log_file: self
                .log_file
                .or(file.log_file)
                .unwrap_or_else(|| "client.logs".into()),
            transport: self.transport.merge(file.file_transport),
            client_id,
            generated_id,
            listen: self
                .listen
                .or(file.listen)
                .unwrap_or_else(|| SocketAddr::from(([127, 0, 0, 1], 8080))),
            socks5_listen: self.socks5_listen.or(file.socks5_listen),
            forward: self.forward.or(file.forward),
            tunnel_targets: prefer_cli_list(self.tunnel_target, file.tunnel_target),
        })
    }
}

fn persist_client_id(path: &Path) -> Result<Uuid, Box<dyn Error>> {
    let is_toml = path.extension().is_some_and(|ext| ext == "toml");
    let path = path.canonicalize()?;
    let source = fs::read_to_string(&path)?;
    let existing: ClientOptions = if is_toml {
        toml::from_str(&source)?
    } else {
        serde_yaml_ng::from_str(&source)?
    };
    if let Some(id) = existing.client_id {
        return Ok(id);
    }
    let id = Uuid::new_v4();
    let updated = if is_toml {
        format!("client_id = \"{id}\"\n{source}")
    } else {
        let appended = format!("{source}\nclient_id: \"{id}\"\n");
        if serde_yaml_ng::from_str::<ClientOptions>(&appended)
            .is_ok_and(|options| options.client_id == Some(id))
        {
            appended
        } else {
            let mut config: serde_yaml_ng::Mapping = serde_yaml_ng::from_str(&source)?;
            config.insert("client_id".into(), id.to_string().into());
            serde_yaml_ng::to_string(&config)?
        }
    };
    let temporary = path.with_file_name(format!(".filevpn-{id}.tmp"));
    let result = (|| -> std::io::Result<()> {
        use std::io::Write;
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)?;
        file.set_permissions(fs::metadata(&path)?.permissions())?;
        file.write_all(updated.as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temporary, &path)
    })();
    if let Err(error) = result {
        let _ = fs::remove_file(&temporary);
        return Err(format!("cannot save client_id to {}: {error}", path.display()).into());
    }
    Ok(id)
}

pub(crate) struct ClientSettings {
    pub(crate) terminal: TerminalMode,
    pub(crate) directory: Option<PathBuf>,
    pub(crate) log_file: PathBuf,
    pub(crate) transport: TransportOptions,
    pub(crate) client_id: Uuid,
    pub(crate) generated_id: bool,
    pub(crate) listen: SocketAddr,
    pub(crate) socks5_listen: Option<SocketAddr>,
    pub(crate) forward: Option<Forward>,
    pub(crate) tunnel_targets: Vec<TunnelRule>,
    pub(crate) idle_timeout: std::time::Duration,
}

fn prefer_cli_list<T>(cli: Vec<T>, file: Vec<T>) -> Vec<T> {
    if cli.is_empty() { file } else { cli }
}

fn deserialize_rules<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<TunnelRule>, D::Error> {
    Vec::<String>::deserialize(deserializer)?
        .into_iter()
        .map(|rule| rule.parse().map_err(serde::de::Error::custom))
        .collect()
}

fn load_optional<T: Default + DeserializeOwned>(path: Option<&Path>) -> Result<T, Box<dyn Error>> {
    path.map(load).transpose().map(Option::unwrap_or_default)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ConfigRole {
    Client,
    Server,
}

impl std::fmt::Display for ConfigRole {
    fn fmt(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Client => out.write_str("client"),
            Self::Server => out.write_str("server"),
        }
    }
}

pub(crate) fn detect_role(path: &Path) -> Result<ConfigRole, Box<dyn Error>> {
    let source = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let extension = path.extension().and_then(|extension| extension.to_str());
    let keys: Vec<String> = match extension {
        Some("toml") => toml::from_str::<toml::Table>(&source)
            .map_err(|error| {
                format!(
                    "invalid configuration in {}: {}",
                    path.display(),
                    error.message()
                )
            })?
            .keys()
            .cloned()
            .collect(),
        Some("yaml" | "yml") => serde_yaml_ng::from_str::<serde_yaml_ng::Mapping>(&source)
            .map_err(|error| format!("invalid configuration in {}: {error}", path.display()))?
            .keys()
            .map(|key| key.as_str().unwrap_or_default().to_owned())
            .collect(),
        _ => {
            return Err(format!(
                "{}: expected a .toml, .yaml, or .yml configuration file",
                path.display()
            )
            .into());
        }
    };
    let has_server = keys.iter().any(|key| {
        matches!(
            key.as_str(),
            "allow_targets" | "allow_all_targets" | "client_ids" | "use_system_proxy"
        )
    });
    let has_client = keys.iter().any(|key| {
        matches!(
            key.as_str(),
            "listen" | "socks5_listen" | "tunnel_targets" | "forward"
        )
    });
    if has_server && has_client {
        return Err(format!(
            "{} mixes client and server configuration fields",
            path.display()
        )
        .into());
    }
    Ok(if has_server {
        ConfigRole::Server
    } else {
        ConfigRole::Client
    })
}

pub(crate) fn load<T: DeserializeOwned>(path: &Path) -> Result<T, Box<dyn Error>> {
    let source = fs::read_to_string(path)
        .map_err(|error| format!("cannot read {}: {error}", path.display()))?;
    let extension = path.extension().and_then(|extension| extension.to_str());
    let result = match extension {
        Some("toml") => toml::from_str(&source).map_err(|error| error.message().to_owned()),
        Some("yaml" | "yml") => serde_yaml_ng::from_str(&source).map_err(|error| error.to_string()),
        _ => {
            return Err(format!(
                "{}: expected a .toml, .yaml, or .yml configuration file",
                path.display()
            )
            .into());
        }
    };
    result.map_err(|error| format!("invalid configuration in {}: {error}", path.display()).into())
}
