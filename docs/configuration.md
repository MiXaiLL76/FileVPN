# YAML configuration

Pass a separate YAML file to each endpoint:

```sh
filevpn server --config server.yaml
filevpn client --config client.yaml
```

Use a `.yaml` or `.yml` extension. FileVPN also accepts `.toml`. Relative paths are resolved from the process working directory. Explicit command-line options override the corresponding file settings. Repeated CLI options replace the entire corresponding YAML list.

## Dashboard and logs

Set the top-level `terminal` key in either YAML file:

```yaml
terminal: cli
```

| Value  | Behavior                                                                                                     |
| ------ | ------------------------------------------------------------------------------------------------------------ |
| `auto` | Default. Opens the dashboard when standard input and output are interactive, and prints log lines otherwise. |
| `tui`  | Opens the dashboard. Requires an interactive terminal.                                                       |
| `cli`  | Prints log lines.                                                                                            |

Use `--cli` or `--tui` to override the file for one run.

The dashboard shows active connections and the latest 100 completed connections. It lists each destination, route, protocol, connection setup time, payload bytes, and current transfer rate. The client header shows its UUID. Payload is the number of relayed TCP bytes in both directions. FileVPN carries a byte stream, so application file boundaries are unavailable. Use the arrow keys to scroll, Tab to sort by bytes, and Q to exit.

Both YAML files accept a top-level `log_file`:

```yaml
log_file: ./client.logs
```

The server defaults to `server.logs` and the client defaults to `client.logs`. FileVPN appends to the file in both terminal modes. Relative paths are based on the working directory. For an explicit path, `--log-file` overrides the YAML value. Create the parent directory before starting FileVPN.

## Shared-directory configuration

Create a writable directory both endpoints can see. Each YAML file can use a different local path to the same directory. The [shared-folder example](examples/shared-folder/index.md) includes downloadable files and a complete host-to-VM setup.

**server.yaml**

```yaml
directory: ./mailbox
client_ids:
  - "58a22a03-a819-47c6-808b-1aeef34ce24d"
allow_targets:
  - "192.0.2.10:443"
```

**client.yaml**

```yaml
directory: ./mailbox
client_id: "58a22a03-a819-47c6-808b-1aeef34ce24d"
listen: "127.0.0.1:8181"
tunnel_targets:
  - "*.ai.example.com"
  - "login.internal.example.com"
```

Replace the sample destination and names with your own. The server resolves tunneled names and applies `allow_targets` to the resulting IP addresses and the requested port. To allow every TCP destination reachable from the server, replace the entire `allow_targets` block with `allow_all_targets: true`. Use that policy with trusted clients and private storage.

## Server fields

| YAML key            | Type                     | Behavior                                                                                                                                                   |
| ------------------- | ------------------------ | ---------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `client_ids`        | List of UUID strings     | Allowed clients. At least one UUID is required. The server also accepts a single `client_id`.                                                              |
| `allow_targets`     | List of socket addresses | Exact IP and port pairs the server can dial. Use `"[2001:db8::10]:443"` for IPv6.                                                                          |
| `allow_all_targets` | Boolean                  | Defaults to `false`. Set to `true` in place of `allow_targets` to allow every destination.                                                                 |
| `use_system_proxy`  | Boolean                  | Defaults to `false`. Enables outbound HTTP CONNECT using the server process environment. CLI override: `--use-system-proxy` or `--use-system-proxy=false`. |
| `directory`         | Path string              | Required for file storage.                                                                                                                                 |
| `transport`         | Mapping                  | Backend settings shared by client and server. Defaults to file storage.                                                                                    |
| `idle_timeout_secs` | Integer                  | Close a tunnel after this many seconds without payload in either direction. Defaults to `300`.                                                             |

With `use_system_proxy: true`, the server reads `HTTPS_PROXY` for destination port 443 and `HTTP_PROXY` for other ports. `ALL_PROXY` supplies a fallback. The destination protocol is opaque to the server, so port 443 is the convention for choosing the HTTPS proxy. Either variable can point to an `http://` or `https://` proxy that supports CONNECT to the requested port. The proxy URL may include Basic authentication credentials. Keep those credentials in the server process environment.

`NO_PROXY` is a comma-separated list of destination hostnames, domain suffixes, IPs, or CIDRs. Matching entries and destinations without a configured proxy connect directly. CIDRs apply to IP destinations. A configured proxy that fails causes the tunnel to fail. With `allow_targets`, the server resolves names locally and sends only approved IP:port pairs to the proxy. With `allow_all_targets`, the proxy can resolve tunneled hostnames itself. These settings route destination connections from the server. On Windows, set the environment variables for the server process independently of `netsh winhttp`.

## Client fields

| YAML key            | Type            | Behavior                                                                                                                    |
| ------------------- | --------------- | --------------------------------------------------------------------------------------------------------------------------- |
| `client_id`         | UUID string     | Must be authorized on the server. If omitted, the client generates a UUID and saves it to the YAML file.                    |
| `listen`            | Socket address  | HTTP proxy loopback listener (CONNECT and absolute-form HTTP requests). Defaults to `127.0.0.1:8080`.                       |
| `socks5_listen`     | Socket address  | Optional SOCKS5 CONNECT loopback listener.                                                                                  |
| `tunnel_targets`    | List of strings | DNS names, DNS wildcards, IP addresses, or CIDRs selected for tunneling.                                                    |
| `forward`           | Mapping         | Optional fixed TCP forward with a loopback `listen` address and a destination `target` IP and port. Always uses the tunnel. |
| `directory`         | Path string     | Required for file storage.                                                                                                  |
| `transport`         | Mapping         | Backend settings shared by client and server. Defaults to file storage.                                                     |
| `idle_timeout_secs` | Integer         | Close a tunnel after this many seconds without payload in either direction. Defaults to `300`.                              |

### Routing and DNS

- An omitted or empty `tunnel_targets` tunnels all proxied TCP connections. The server resolves hostnames on the tunneled route.
- An exact or wildcard hostname match sends the name to the server for DNS resolution. Matching is case-insensitive. Quote wildcards in YAML. The rule `"*.ai.example.com"` matches subdomains at any depth. Add `"ai.example.com"` separately to include the parent domain.
- For a hostname outside the DNS rules, the client resolves it locally and checks the resulting addresses against IP and CIDR rules. A matching IP or CIDR tunnels only the matching addresses. Other destinations connect directly from the client.
- With SOCKS5, use a proxy URL such as `socks5h://127.0.0.1:1080` so the application passes the hostname to FileVPN.

## Storage fields

Set the same backend and namespace on both endpoints. Run one server per namespace.

| YAML key under `transport`           | Applies to | Value                                                                                                                   |
| ------------------------------------ | ---------- | ----------------------------------------------------------------------------------------------------------------------- |
| `kind`                               | All        | `file` (default), `s3`, or `webdav`.                                                                                    |
| `endpoint`                           | S3, WebDAV | Custom S3 endpoint or the base WebDAV collection URL. Required for WebDAV. For AWS S3, omit it to use the SDK endpoint. |
| `bucket`                             | S3         | Required bucket name.                                                                                                   |
| `region`                             | S3         | Region string. When omitted, the AWS SDK uses its configuration chain.                                                  |
| `path_style`                         | S3         | Boolean. Defaults to `true` with a custom endpoint and `false` otherwise.                                               |
| `prefix`                             | S3, WebDAV | Namespace, default `filevpn`. Use 1–128 ASCII letters, digits, hyphens, or underscores.                                 |
| `access_key_id`, `secret_access_key` | S3         | Optional static credential pair. Supply both fields together.                                                           |
| `session_token`                      | S3         | Optional token used with temporary credentials. Supply it with the key pair.                                            |
| `username`, `password`               | WebDAV     | Optional Basic Auth credentials. Supply both fields together and use HTTPS.                                             |

For file storage, set `directory` at the top level. The filesystem must make completed writes visible to both endpoints and support atomic rename within a directory.

For S3, FileVPN checks YAML, the process environment, and `.env`, in that order. When none supply keys, it uses the AWS SDK credential chain. See the [S3 credentials example](examples/s3/index.md#configure-credentials) for variable names and file locations.

For WebDAV, FileVPN checks YAML, the process environment, and `.env`, in that order. When none supply credentials, it connects anonymously. See the [WebDAV Basic Auth example](examples/web-dav/index.md#configure-basic-auth) for variable names and file locations.
