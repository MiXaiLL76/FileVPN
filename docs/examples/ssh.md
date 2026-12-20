# SSH through FileVPN

OpenSSH can use FileVPN's SOCKS5 or HTTP CONNECT listener as a TCP proxy. The same setup supports SSH port forwarding and connections through an SSH jump host.

## Configure FileVPN

Start with the [shared-folder example](shared-folder/index.md). Keep the same `client_id` and mailbox on both sides. Set the client listeners and route the SSH hostname through FileVPN:

```yaml
listen: "127.0.0.1:8181"
socks5_listen: "127.0.0.1:1080"
tunnel_targets:
  - ssh.example.com
```

Replace `allow_all_targets` in the server configuration with an exact TCP destination. Use the IP address that the FileVPN server resolves for `ssh.example.com`, and adjust the port if `sshd` uses a different one.

```yaml
allow_targets:
  - "192.0.2.10:22"
```

## Connect with OpenSSH

With OpenBSD-compatible `nc` (for example, `netcat-openbsd` on Debian):

```sh
ssh -o 'ProxyCommand=nc -X 5 -x 127.0.0.1:1080 %h %p' user@ssh.example.com
ssh -o 'ProxyCommand=nc -X connect -x 127.0.0.1:8181 %h %p' user@ssh.example.com
```

With Ncat, including on Windows:

```sh
ssh -o "ProxyCommand=ncat --proxy 127.0.0.1:1080 --proxy-type socks5 --proxy-dns remote %h %p" user@ssh.example.com
```

For HTTP CONNECT with Ncat, use `--proxy 127.0.0.1:8181 --proxy-type http`. See the [nc manual](https://man.openbsd.org/nc) and [Ncat proxy options](https://nmap.org/book/ncat-man.html).

## Connect through a jump host

For this setup, replace `ssh.example.com` in `tunnel_targets` with `bastion.example.com` and allow the bastion's IP and SSH port on the FileVPN server. The first SSH connection goes through FileVPN to the bastion. The bastion resolves and connects to `app.internal.example.com`, so it needs TCP reachability to that host and permission to forward to port 22, as controlled by `AllowTcpForwarding` and `PermitOpen`.

Add these entries to `~/.ssh/config` (`%USERPROFILE%\.ssh\config` on Windows). Set `ProxyCommand` on the bastion entry and `ProxyJump` on the final host entry. OpenSSH uses the first of these two options that applies to any given host. See the [OpenSSH client configuration manual](https://man.openbsd.org/ssh_config#ProxyJump).

```sshconfig
Host filevpn-bastion
    HostName bastion.example.com
    User jumpuser
    ProxyCommand nc -X 5 -x 127.0.0.1:1080 %h %p
    ServerAliveInterval 10

Host internal-app
    HostName app.internal.example.com
    User appuser
    ProxyJump filevpn-bastion
```

Run `ssh internal-app`. With only the `filevpn-bastion` entry configured, the equivalent is `ssh -J filevpn-bastion appuser@app.internal.example.com`. OpenSSH authenticates to both hosts and checks both host keys. FileVPN's `allow_targets` covers only the bastion in this setup.

## Forward ports through SSH

For example, after configuring `internal-app`:

```sh
ssh -N -o ExitOnForwardFailure=yes -L 127.0.0.1:8080:127.0.0.1:80 internal-app
ssh -N -o ExitOnForwardFailure=yes -D 127.0.0.1:1081 internal-app
```

The first command exposes the final SSH host's loopback web service on local port 8080. The second runs an SSH SOCKS proxy on local port 1081, separate from FileVPN's listener on 1080. The final SSH server opens forwarded connections and applies its forwarding policy. The same options work with a direct SSH connection through FileVPN.

FileVPN closes tunnels after 30 seconds without TCP payload progress in either direction. Set `ServerAliveInterval 10` on the OpenSSH connection that traverses FileVPN if it needs to stay open while idle.

## Verification

A local Linux test used the shared-directory transport, OpenSSH 10.0, and OpenBSD netcat. Two loopback SSH servers acted as the bastion and final host.

- SSH authenticated and ran a remote command through each FileVPN listener.
- The FileVPN server allowed only the bastion's IP and port. A direct SOCKS5 request for the final host was rejected, and an SSH command through `ProxyJump` succeeded.
- Both `-L` and `-D` through the jump connection retrieved the expected HTTP response from a service on the final host's loopback interface.
