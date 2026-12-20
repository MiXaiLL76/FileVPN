# FileVPN

<p align="center">
  <img src="docs/assets/filevpn-banner.svg" alt="FileVPN — a TCP tunnel over shared storage">
</p>

<p align="center">
  <a href="https://github.com/MiXaiLL76/FileVPN/releases"><strong>Download</strong></a> ·
  <a href="https://mixaill76.github.io/FileVPN/"><strong>Documentation</strong></a> ·
  <a href="docs/configuration.md"><strong>Configuration</strong></a> ·
  <a href="docs/examples/ssh.md"><strong>SSH &amp; ProxyJump</strong></a>
</p>

FileVPN connects TCP applications to destinations reachable from another machine. The client exposes a local HTTP CONNECT or SOCKS5 proxy, and the server opens the destination socket. The two endpoints exchange frames through a **shared folder**, **S3-compatible storage**, or **WebDAV**. Both endpoints need access to the same storage.

| I want to…                                                   | Start here                                                                 |
| ------------------------------------------------------------ | -------------------------------------------------------------------------- |
| Connect an application on my host through a VPN-connected VM | [Shared folder](docs/examples/shared-folder/index.md)                      |
| Use object storage or a WebDAV server                        | [S3](docs/examples/s3/index.md) · [WebDAV](docs/examples/web-dav/index.md) |
| Run SSH, use a bastion, or forward ports                     | [SSH & ProxyJump](docs/examples/ssh.md)                                    |
| Tunnel only selected hosts or networks                       | [Split routing and DNS](docs/configuration.md#routing-and-dns)             |

## Quick start

Download a [release](https://github.com/MiXaiLL76/FileVPN/releases) for Linux, macOS, or Windows. To build from source, use Rust 1.97, a C toolchain, and CMake:

```sh
cargo build --locked --release
```

Set up the two YAML files and writable mailbox from the [shared-folder walkthrough](docs/examples/shared-folder/index.md). Run each endpoint where it can access the mailbox:

```sh
# On the machine that reaches the destination
filevpn server --config server.yaml

# On the machine running the application
filevpn client --config client.yaml
```

Point the application at the local proxy. For the shared-folder example, replace the sample hostname with one in your `tunnel_targets`:

```sh
curl --proxy http://127.0.0.1:8181 https://app.ai.example.com/
```

## How it works

```mermaid
flowchart LR
    App["TCP application"] --> Client["FileVPN client"]
    Client <-->|"Session frames"| Store["Shared folder, S3, or WebDAV"]
    Store <-->|"Session frames"| Server["FileVPN server"]
    Server -->|"TCP"| Target["Allowed destination"]
    Client -.->|"Optional direct route"| Direct["Other destinations"]
```

- **Routing.** Each proxied connection uses the tunnel by default. Configure `tunnel_targets` with IP addresses, DNS names, or CIDRs to choose which connections go through the server. With a matching hostname rule, the server resolves the destination.
- **Connection setup.** The server checks the client UUID and destination policy before dialing. The client confirms CONNECT once the destination socket opens.
- **Streaming.** Each direction has its own sequence and one outstanding frame. FileVPN preserves TCP half-close so the other side can continue sending. The server handles up to 32 simultaneous tunnel sessions, and each client handles up to 32 local proxy connections.

See the [wire protocol](docs/protocol.md) for frame layouts, acknowledgements, polling, and cleanup.
