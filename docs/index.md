<div class="fv-hero" markdown>
<div class="fv-hero__brand" markdown>
<img src="assets/filevpn.svg" alt="" width="48" height="48">

# FileVPN

A TCP tunnel carried by storage you already control.

</div>

Applications use a local HTTP CONNECT or SOCKS5 proxy. A server on another network claims the session through a shared folder, WebDAV, or S3-compatible storage and opens only the destinations you allow.

<div class="fv-actions">
<a class="fv-button" href="#quick-start">Quick start</a>
<a class="fv-button" href="generator/">Config generator</a>
<a class="fv-button" href="https://github.com/MiXaiLL76/FileVPN/releases">Download releases</a>
<a class="fv-button" href="diagnostics/">Diagnostics</a>
</div>
</div>

## Start here

<div class="fv-cards">
  <div class="fv-card">
    <h3><a href="#quick-start">Quick start</a></h3>
    <p>Choose a scenario and transport, then run the server and client from the command tabs.</p>
  </div>
  <div class="fv-card">
    <h3><a href="generator/">Generator</a></h3>
    <p>Create a matching <code>client.yaml</code> and <code>server.yaml</code> locally in your browser, with explicit destinations and no embedded secrets.</p>
  </div>
  <div class="fv-card">
    <h3><a href="https://github.com/MiXaiLL76/FileVPN/releases">Download</a></h3>
    <p>Get release archives for Linux x86_64, Windows x86_64, and macOS arm64 or x86_64, plus the Docker image and checksums.</p>
  </div>
</div>

## Build a path

Choose a scenario and a transport. The traffic path and links update for the combination; use the generator to produce the matching YAML files.

<div data-fv-home>
  <div class="fv-chooser">
    <fieldset class="fv-choice-group">
      <legend>Scenario</legend>
      <div class="fv-choice-row">
        <input type="radio" name="fv-scenario" id="fv-scenario-proxy" value="proxy" checked>
        <label for="fv-scenario-proxy">Application proxy</label>
        <input type="radio" name="fv-scenario" id="fv-scenario-ssh" value="ssh">
        <label for="fv-scenario-ssh">SSH / ProxyJump</label>
        <input type="radio" name="fv-scenario" id="fv-scenario-forward" value="forward">
        <label for="fv-scenario-forward">Fixed TCP forward</label>
      </div>
    </fieldset>
    <fieldset class="fv-choice-group">
      <legend>Transport</legend>
      <div class="fv-choice-row">
        <input type="radio" name="fv-transport" id="fv-transport-file" value="file" checked>
        <label for="fv-transport-file">Shared folder</label>
        <input type="radio" name="fv-transport" id="fv-transport-webdav" value="webdav">
        <label for="fv-transport-webdav">WebDAV</label>
        <input type="radio" name="fv-transport" id="fv-transport-s3" value="s3">
        <label for="fv-transport-s3">S3</label>
      </div>
    </fieldset>
  </div>

<div class="fv-selection-panel">
    <p><strong data-fv-scenario-label>Application proxy</strong> with <strong data-fv-transport-label>Shared folder</strong></p>
    <p class="fv-hint" data-fv-scenario-description>Point an application at the local HTTP CONNECT or SOCKS5 listener. Matching tunnel_targets go through the server; other destinations can connect directly from the client.</p>
    <p class="fv-hint" data-fv-transport-description>Both endpoints read and write session frames in the same directory. Create a mailbox directory and grant both processes read, create, rename, and delete permission.</p>
    <p><a class="fv-button fv-button--small" data-fv-open-generator href="generator/?transport=file">Open the config generator</a> <a class="fv-button fv-button--small" data-fv-guide-link href="examples/shared-folder/">Shared-folder walkthrough</a></p>
  </div>

<div class="fv-diagram" data-fv-diagram role="img" aria-label="Application proxy traffic path through a Shared folder storage backend">
    <div class="fv-node" data-fv-node-app>
      <strong>TCP application</strong>
      <span>Browser, curl, or any HTTP/SOCKS client</span>
    </div>
    <div class="fv-arrow" aria-hidden="true">→</div>
    <div class="fv-node" data-fv-node-client>
      <strong>FileVPN client</strong>
      <span>Local HTTP CONNECT and SOCKS5 proxy</span>
    </div>
    <div class="fv-arrow" aria-hidden="true">⇄</div>
    <div class="fv-node fv-node--store" data-fv-node-store>
      <strong>Shared folder</strong>
      <span>Directory or network share with atomic rename</span>
    </div>
    <div class="fv-arrow" aria-hidden="true">⇄</div>
    <div class="fv-node" data-fv-node-server>
      <strong>FileVPN server</strong>
      <span>Exit in the remote network</span>
    </div>
    <div class="fv-arrow" aria-hidden="true">→</div>
    <div class="fv-node" data-fv-node-target>
      <strong>Allowed destination</strong>
      <span>Resolved and dialed by the server</span>
    </div>
  </div>
  <p class="fv-path-legend">Only connections matching <code>tunnel_targets</code> use the storage path; other proxied destinations can connect directly from the client. The server dials only destinations allowed by its policy.</p>
</div>

## Quick start

1. Download the [latest release](https://github.com/MiXaiLL76/FileVPN/releases) for your platform, or build from source with Rust 1.97 and `cargo build --locked --release`.
2. Create `client.yaml` and `server.yaml` with the [config generator](generator/) or use a ready-made example: [shared folder](examples/shared-folder/index.md), [WebDAV](examples/web-dav/index.md), or [S3](examples/s3/index.md).
3. Put the server on a machine that can reach your allowed destinations and the client where your application runs. Both endpoints need access to the same storage. For shared-folder transport, create the shared directory or mount it at the path in each config before running `filevpn check`.
4. Start the server first, then the client. Use the commands for your platform:

<div class="fv-tabs">
<div class="fv-tab-labels" role="tablist" aria-label="Command platform">
<input type="radio" name="fv-os-tab" id="fv-os-unix" checked>
<label for="fv-os-unix" role="tab">Linux / macOS</label>
<input type="radio" name="fv-os-tab" id="fv-os-windows">
<label for="fv-os-windows" role="tab">Windows</label>
</div>
<div class="fv-tab-panel" data-fv-tab-panel="unix" role="tabpanel">
<pre><code class="language-sh"># Server machine: validate the config and start the tunnel
./filevpn check --config server.yaml
./filevpn server --config server.yaml

# Client machine: validate, start, and test through the local proxy

./filevpn check --config client.yaml
./filevpn client --config client.yaml
curl --proxy http://127.0.0.1:8181 https://app.ai.example.com/
</code></pre>

</div>
<div class="fv-tab-panel" data-fv-tab-panel="windows" role="tabpanel">
<pre><code class="language-powershell"># Server machine: validate the config and start the tunnel
.\filevpn.exe check --config server.yaml
.\filevpn.exe server --config server.yaml

# Client machine: validate, start, and test through the local proxy

.\\filevpn.exe check --config client.yaml
.\\filevpn.exe client --config client.yaml
curl.exe --proxy http://127.0.0.1:8181 https://app.ai.example.com/
</code></pre>

</div>
</div>

Replace `app.ai.example.com` with a hostname in `tunnel_targets` and an allowed destination. A `200 Connection Established` response confirms that the server opened the TCP connection. If something fails, follow the [diagnostics guide](diagnostics/) and its `filevpn check` examples.

## How it works

```mermaid
flowchart LR
    App["TCP application"] --> Client["FileVPN client"]
    Client <-->|"Session frames"| Store["Shared folder, S3, or WebDAV"]
    Store <-->|"Session frames"| Server["FileVPN server"]
    Server -->|"TCP"| Target["Allowed destination"]
    Client -.->|"Optional direct route"| Direct["Other destinations"]
```

- **Routing.** An omitted or empty `tunnel_targets` tunnels every proxied connection. Exact and wildcard DNS rules send the hostname to the server for resolution; IP and CIDR rules select the matching resolved addresses. Other destinations connect directly from the client.
- **Connection setup.** The server checks the client UUID and destination policy before dialing. The client confirms CONNECT once the destination socket opens.
- **Streaming.** Each direction has its own sequence and one outstanding frame. FileVPN preserves TCP half-close, supports 32 simultaneous tunnel sessions per server, and handles 32 local proxy connections per client.

Continue with the [configuration reference](configuration.md), [SSH and ProxyJump](examples/ssh.md), or the [wire protocol](protocol.md).
