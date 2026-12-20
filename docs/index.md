# FileVPN

FileVPN is a storage-backed TCP tunnel. Applications open connections through a local HTTP CONNECT or SOCKS5 CONNECT proxy. Each tunneled connection creates a session in shared storage. A separate FileVPN server claims the session and opens a TCP connection to an allowed destination.

Use a shared directory, an S3-compatible bucket, or WebDAV to carry frames between endpoints. The client can select tunnel or direct routing by IP, DNS name, or CIDR.

- Follow the [shared-folder example](examples/shared-folder/index.md) to run FileVPN between a host and a VPN-connected VM.
- Choose a backend and set access rules in the [configuration reference](configuration.md).
- Read the [wire protocol](protocol.md) for session lifecycle and delivery behavior.
- Download builds from [GitHub Releases](https://github.com/MiXaiLL76/FileVPN/releases).
