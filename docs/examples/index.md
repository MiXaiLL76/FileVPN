# FileVPN examples

[Shared folder between a host and a VPN-connected VM](shared-folder/index.md) runs HTTP CONNECT through the VM and resolves tunneled hostnames there.
[SSH through FileVPN](ssh.md) covers SOCKS5, HTTP CONNECT, port forwarding, and ProxyJump.

| End-to-end example         | Status                                                       |
| -------------------------- | ------------------------------------------------------------ |
| [S3 storage](s3/index.md)  | Configuration available. Provider verification pending.      |
| [WebDAV](web-dav/index.md) | Verified with HTTPS, Basic Auth, and a 64 KiB TCP echo test. |
| NFS                        | TBD                                                          |
| Samba / SMB                | TBD                                                          |
