# Repository Guidelines

## Project Structure & Module Organization

FileVPN is a Rust 2024 TCP tunnel with HTTP CONNECT and SOCKS5 entry points. The CLI and configuration live in `src/main.rs` and `src/config.rs`. Session handling and TCP relay logic live in `src/session.rs` and `src/tunnel.rs`. Keep backend-specific I/O in `src/transport/` and frame encoding in `src/protocol.rs`. Integration tests live in `tests/file_connect.rs`. YAML configurations and end-to-end examples are in `docs/examples/`, and protocol details and decisions are in `docs/`.

## Build, Test, and Development Commands

Run these commands from the repository root.

- `cargo build --locked` builds the debug binary using the checked-in dependency versions.
- `cargo test --locked` runs unit and integration tests. TCP tests need access to loopback sockets.
- `cargo fmt --check` checks formatting. `cargo clippy --locked --all-targets -- -D warnings` checks lint compliance.

## Coding Style & Configuration

Use rustfmt defaults, including four-space indentation. Use `snake_case` for functions and modules and `UpperCamelCase` for types. Keep asynchronous queues bounded and retain existing timeout and cleanup behavior when changing a transport. Expose operational settings through CLI flags and config files, with explicit flags taking precedence. Keep shipped examples in YAML. Supply credentials through environment variables or the AWS credential chain.

## Testing Guidelines

Use descriptive `snake_case` test names that state the behavior under test. Keep unit tests next to their modules and exercise socket-to-socket behavior in `tests/`. For transport changes, verify the affected backend and report the environment used. The [examples index](docs/examples/index.md) tracks end-to-end examples.

## Commits & Pull Requests

Follow the existing `feat: <imperative summary>` convention for features. Keep commits focused. Describe behavioral and configuration changes in the pull request, link any relevant issue, and report the checks and backends actually tested. Update the protocol documentation when wire behavior changes.
