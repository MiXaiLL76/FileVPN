# HTTP CONNECT through a shared folder

Run the FileVPN client on the host and the server in a VPN-connected VM. The client listens on `127.0.0.1:8181` and sends connections matching `tunnel_targets` through the shared folder. For hostname matches, the server resolves the name using the VM's DNS and opens the TCP connection. The client opens all other proxied connections directly from the host.

## Set up the shared folder

1. Run `make build-all` from the repository root. The Windows executable is at `target/dist/bin/windows-x86_64/filevpn.exe` and the Linux executable is at `target/dist/bin/linux-x86_64/filevpn`.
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

On Linux, use `./filevpn` with the same arguments.

## Test from the host

Replace the example hostname with a service the VM can reach:

```powershell
curl.exe -v --proxy http://127.0.0.1:8181 https://app.ai.example.com/
```

`200 Connection Established` confirms that the VM opened a TCP connection. The server log shows the requested hostname and the address resolved by the VM. If the application redirects to a sign-in service, check that its hostname also appears in the server log.

To check direct routing, repeat the request with a public HTTPS site outside `tunnel_targets`. The client should reach it from the host while the FileVPN server in the VM is stopped.
