# HTTP CONNECT through a shared folder

Run the FileVPN client on the host and the server in a VPN-connected VM. The client listens on `127.0.0.1:8181` and sends connections matching `tunnel_targets` through the shared folder. For hostname matches, the server opens the destination connection from the VM, either directly or through its configured proxy. The client opens all other proxied connections directly from the host.

## Set up the shared folder

1. On Linux, run `make build-all` from the repository root for the Linux and Windows archives. On macOS, run `make release-macos` for the native archive. Extract the archive and use `filevpn.exe` on Windows or `filevpn` on Linux and macOS.
2. Copy the executable and both configuration files, [server.yaml](server.yaml) and [client.yaml](client.yaml), to a folder visible from the host and VM. Create a `mailbox` subdirectory. Both processes need permission to read, create, rename, and delete files there.
3. Replace the sample names in `client.yaml` with your own. The rule `*.ai.example.com` matches subdomains at any depth. Add a separate rule for the sign-in hostname if the application redirects to a different domain.

The server configuration uses `allow_all_targets: true`, which lets the configured client connect to any TCP destination reachable from the VM. Restrict access to the shared folder to trusted participants. If you change the UUID, set the same `client_id` in both files.

## Start the server and client

Open a terminal in the shared folder on each machine. For example, the path might be `D:\VM_SHARE_FOLDER\FileVPN` on a Windows host and `Z:\SHARE\FileVPN` in the VM. Both configurations use `./mailbox` relative to the terminal's working directory.

```powershell
# In the VM, with the VPN connected
.\filevpn.exe server --config server.yaml

# On the host, in a separate terminal
.\filevpn.exe client --config client.yaml
```

On Linux and macOS, use `./filevpn` with the same arguments.

## Set the VM's outbound proxy

For an optional upstream proxy on the VM, add `use_system_proxy: true` to [server.yaml](server.yaml) and set these variables before starting the server:

```powershell
$env:HTTP_PROXY = 'http://proxy.example.com:3128'
$env:HTTPS_PROXY = 'http://proxy.example.com:3128'
$env:NO_PROXY = 'localhost,127.0.0.1,.internal.example.com,10.0.0.0/8'
.\filevpn.exe server --config server.yaml
```

A tunneled connection to port 443 uses `HTTPS_PROXY` and other tunneled ports use `HTTP_PROXY`. Destinations listed in `NO_PROXY` connect directly from the VM. The upstream proxy must permit HTTP CONNECT to the target port.

## Test from the host

Replace the example hostname with a service the VM can reach:

```powershell
curl.exe -v --proxy http://127.0.0.1:8181 https://app.ai.example.com/
```

`200 Connection Established` confirms that the VM opened a TCP connection. The server log shows the requested destination. If the application redirects to a sign-in service, check that its hostname also appears in the server log.

To check direct routing, repeat the request with a public HTTPS site outside `tunnel_targets`. The client should reach it from the host while the FileVPN server in the VM is stopped.

## Fetch Windows CRLs and OCSP responses through the client

Add the exact CRL and OCSP hostnames from your certificates to the client's `tunnel_targets` and restart the client. The HTTP proxy listener accepts absolute-form HTTP requests for CRL downloads and OCSP, including POST requests with a Content-Length body. HTTPS connections continue to use CONNECT.

On the Windows client machine, first verify an actual CRL URL without `--proxytunnel`:

```powershell
curl.exe --noproxy "" --fail --proxy http://127.0.0.1:8181 http://pki.example.com/CertData/issuing-ca.crl --output issuing-ca.crl
```

To direct WinHTTP traffic to that listener, run these commands from an elevated PowerShell. Use your actual intranet bypass list:

```powershell
netsh winhttp set proxy proxy-server="127.0.0.1:8181" bypass-list="*.hq.root.ad;127.0.0.1;localhost"
netsh winhttp show proxy
```

Then retry the original HTTPS request with certificate revocation checking enabled.

## Transfer a large file

On the VM, open a terminal in a directory containing a test file named `large.bin` and start `python3 -m http.server 9000 --bind 127.0.0.1`. On Windows, use `py -m http.server 9000 --bind 127.0.0.1`. Keep the FileVPN server running.

Start the client with `--tunnel-target localhost` to temporarily route the test request through the VM, then download the file from the host:

```powershell
curl.exe --fail --proxy http://127.0.0.1:8181 --proxytunnel http://localhost:9000/large.bin --output received.bin
```

Compare the SHA-256 digests of the source and received files. Use `Get-FileHash` in PowerShell, `sha256sum` on Linux, or `shasum -a 256` on macOS.

In a local Linux test with both FileVPN processes using the same directory, a 120,000,000-byte download finished in 90 seconds and the SHA-256 digests matched.

FileVPN streams TCP bytes and imposes no total file-size limit. The shared-directory transport carries up to 16 KiB per data frame and waits for each frame to be consumed before publishing the next one in that direction. Transfer speed therefore depends on polling and shared-filesystem latency. The tunnel times out after 30 seconds with no payload progress in either direction. A stalled socket write or frame acknowledgment can also time out.
