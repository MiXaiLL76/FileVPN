# HTTP CONNECT through WebDAV

Run the FileVPN client on the host and the server in a VPN-connected VM. Both endpoints exchange session frames through a private WebDAV collection. The client listens on `127.0.0.1:8181`. The server resolves hostnames that match `tunnel_targets` and opens their TCP connections from the VM. The client opens other proxied connections directly from the host.

## Set up the collection

1. Copy [server.yaml](server.yaml) to the VM and [client.yaml](client.yaml) to the host. Use the same FileVPN build on both machines.
2. Set `transport.endpoint` in both YAML files to the HTTPS URL of an existing WebDAV collection. Both endpoints must reach the same collection and use the same `transport.prefix`. FileVPN creates a child collection named after that prefix.
3. Give both endpoints permission to create collections and list, read, write, and delete objects within the prefix. The required WebDAV methods are `MKCOL`, `PROPFIND`, `HEAD`, `GET`, `PUT`, and `DELETE`. Run one FileVPN server per prefix.
4. Replace the sample domains in `tunnel_targets` and include any separate sign-in hostnames that need the VPN route. Use the same `client_id` on both endpoints.

The sample uses `allow_all_targets: true`, so the authorized client can request any TCP destination reachable from the VM. Use private storage and trusted clients. To restrict destinations to specific IP and port pairs, use the [server policy settings](../../configuration.md#server-fields).

## Configure Basic Auth

Supply the username and password together through any one of the methods below. FileVPN checks YAML first, then the process environment, then `.env`. Use HTTPS for Basic Auth and keep files with real credentials outside version control.

### Option 1: Use a .env file

Put a private `.env` next to `server.yaml` in the VM and next to `client.yaml` on the host. FileVPN loads it automatically. If that file is absent, it looks in the working directory.

```dotenv
FILEVPN_WEBDAV_USER=your-webdav-user
FILEVPN_WEBDAV_PASSWORD=your-webdav-password
```

An existing `.env` that uses `WEBDAV_USER` and `WEBDAV_PASSWORD` also works.

### Option 2: Use a private YAML file

Add `username` and `password` to the existing `transport` block:

```yaml
transport:
  kind: webdav
  endpoint: "https://webdav.example.com/"
  prefix: filevpn-webdav-example
  username: "your-webdav-user"
  password: "your-webdav-password"
```

### Option 3: Set process environment variables

Set `FILEVPN_WEBDAV_USER` and `FILEVPN_WEBDAV_PASSWORD` before starting each endpoint. For example, in PowerShell:

```powershell
$credential = Get-Credential -Message "Enter your WebDAV username and password"
$env:FILEVPN_WEBDAV_USER = $credential.UserName
$env:FILEVPN_WEBDAV_PASSWORD = $credential.GetNetworkCredential().Password
```

Run FileVPN from the same terminal.

## Start the server and client

```powershell
# In the VM, with the VPN connected
.\filevpn.exe server --config server.yaml

# On the host, in a separate terminal
.\filevpn.exe client --config client.yaml
```

On Linux, use `./filevpn` with the same arguments.

## Test from the host

Substitute a hostname reachable from the VM:

```powershell
curl.exe -v --proxy http://127.0.0.1:8181 https://app.ai.example.com/
```

`200 Connection Established` confirms that the VM opened a TCP connection. The server log shows the destination name and the address resolved in the VM.
