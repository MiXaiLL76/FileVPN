# FileVPN

FileVPN is a storage-backed TCP tunnel. A local HTTP CONNECT or SOCKS5 CONNECT proxy accepts application connections, and a remote FileVPN server opens TCP connections to approved destinations. The endpoints exchange frames through shared storage and can operate on separate networks with access to the same backend.

FileVPN supports a shared directory, S3-compatible object storage, and WebDAV.

## How it works

```mermaid
flowchart LR
    App["TCP application"] --> Client["FileVPN client"]
    Client <-->|"Session frames"| Store["Shared directory, S3, or WebDAV"]
    Store <-->|"Session frames"| Server["FileVPN server"]
    Server <-->|"TCP"| Target["Allowed destination"]
    Client -.->|"Optional direct route"| Direct["Other destinations"]
```

1. The client accepts a request on a loopback proxy listener. By default, it tunnels every proxied connection. With split routing enabled, matching IP addresses, DNS names, and CIDRs use the tunnel. A hostname selected for tunneling by name is resolved by the server. Other connections use the client's network directly.
2. Each tunneled connection creates a session UUID, publishes a binary handshake to storage, and waits for the server to claim it. The server checks the client UUID and applies its destination policy before dialing. The client confirms CONNECT only after the server opens the destination socket.
3. Each direction has its own sequence and one outstanding frame. Readers validate and remove frames before forwarding their bytes. TCP half-close is carried through the tunnel, so the opposite direction can continue until it also closes.

The server handles up to 32 simultaneous tunnel sessions. Each client handles up to 32 local proxy connections. Every tunneled TCP connection uses its own session. For frame layouts, acknowledgements, polling, and cleanup, see [Protocol v1](docs/protocol.md).

## Quick start

Build with Rust 1.97 to match the Docker image. The native build also needs a C toolchain and CMake.

```sh
cargo build --locked --release
```

## Configuration and backends

Use the [shared-folder example](docs/examples/shared-folder/index.md) to run the client and server across a host and VPN-connected VM. The [YAML configuration reference](docs/configuration.md) covers routing, destination policy, and storage options. The [examples index](docs/examples/index.md) tracks end-to-end setups.

## Trust and failure model

Restrict storage access to trusted participants. A client UUID is an allowlist identifier. Storage credentials and permissions protect access to shared frames. Use HTTPS for remote storage and keep a separate namespace for each FileVPN server. The proxy relays application bytes as supplied, including existing application TLS.

An interrupted TCP stream must reconnect as a new session. A frame's removal acknowledges that its reader took it from storage, while writing it to the TCP socket is a separate operation. A crash can leave session objects behind.

## Development

```sh
cargo test --locked
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
```

Use `make build-all` on Linux to build and package Linux and Windows x86-64 with Docker Buildx. Run `make release-macos` on macOS to package the native architecture. GitHub Releases builds both Apple Silicon and Intel macOS archives alongside Linux and Windows. Binary archives include the YAML files from `docs/examples/`.

Run `make docs-install` once and `make docs-build` to generate the site in `site/`.
