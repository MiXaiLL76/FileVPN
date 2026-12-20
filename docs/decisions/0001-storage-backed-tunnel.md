# 0001. Use shared storage between a local proxy and a centralized exit

## Context

FileVPN was inspired by [File-Tunnel](https://github.com/fiddyschmitt/File-Tunnel). The design review used snapshot [74365f4](https://github.com/fiddyschmitt/File-Tunnel/tree/74365f4485f8).

- The upstream implementation serializes typed commands with a command number and CRC32. Its upload/download path discards recently seen pairs of command numbers and checksums. [Command.cs](https://github.com/fiddyschmitt/File-Tunnel/blob/74365f4485f8/ft/Commands/Command.cs), [UploadDownload.cs](https://github.com/fiddyschmitt/File-Tunnel/blob/74365f4485f8/ft/Listeners/UploadDownload.cs)
- Its file abstraction covers operations such as range reads and publishing files, with adapters for S3 and WebDAV. [IFileAccess.cs](https://github.com/fiddyschmitt/File-Tunnel/blob/74365f4485f8/ft/IO/Files/IFileAccess.cs), [storage adapters](https://github.com/fiddyschmitt/File-Tunnel/tree/74365f4485f8/ft/IO/Files)
- A dynamic proxy waits for the remote connection result. The upstream TCP tests vary payload size, duplex mode, and connection count. The S3 adapter tests exercise deletion using a fake bucket. [LocalToRemoteTunnel.cs](https://github.com/fiddyschmitt/File-Tunnel/blob/74365f4485f8/ft/Tunnels/LocalToRemoteTunnel.cs), [TcpUnitTests.cs](https://github.com/fiddyschmitt/File-Tunnel/blob/74365f4485f8/ft_tests/TcpUnitTests.cs), [S3AccessTests.cs](https://github.com/fiddyschmitt/File-Tunnel/blob/74365f4485f8/ft_tests/S3AccessTests.cs)

The Rust implementation was written independently. File-Tunnel's MIT notice applies to copies or substantial portions of its source. [File-Tunnel license](https://github.com/fiddyschmitt/File-Tunnel/blob/74365f4485f8/LICENSE.md)

## Decision

Use a centralized exit. The FileVPN client accepts a local CONNECT request, chooses a route, and sends frames through a shared backend when the route calls for tunneling. The server discovers the session, checks policy, and opens an outgoing TCP connection. This topology supports several clients that can reach the same storage but cannot directly connect to the exit process.

Define a versioned frame format with distinct client and session identifiers and sequence numbers per direction. The proxy parser and TCP relay operate independently of backend selection. FileVPN uses its own [wire protocol](../protocol.md). Each backend implements frame delivery, flow control, session discovery, and cleanup around that shared protocol.

The directory transport closes a temporary file before publishing it by rename and opens the destination path again on each read. This preserves the short-lived handles that matter to SMB and NFS. S3 and WebDAV publish sequence-specific objects with conditional PUT and use provider APIs for discovery and cleanup. [File-Tunnel isolated I/O option](https://github.com/fiddyschmitt/File-Tunnel/blob/74365f4485f8/ft/CLI/ReusableFileOptions.cs)

## Consequences

The independent client and exit processes need a shared storage namespace with suitable permissions and visibility guarantees. Polling, frame size, and a single outstanding frame per direction affect latency, throughput, and API request volume. Application connections are established again after a failure.
