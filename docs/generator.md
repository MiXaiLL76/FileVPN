# Configuration generator

Build a matching `client.yaml` and `server.yaml` pair for a shared folder, WebDAV, or S3-compatible storage. The form runs entirely in your browser: fields are validated locally, YAML is rendered locally, and nothing is uploaded to a server.

The generator creates one shared client UUID for both endpoints. Server destinations are limited to the exact IP and port pairs you list by default; `allow_all_targets` is an explicit opt-in. Credentials are never embedded in YAML: the generated files name the environment variables or `.env` entries to use instead.

<noscript>
<div class="fv-noscript">
JavaScript is disabled. You can still download the ready-made YAML examples: <a href="examples/shared-folder/server.yaml">shared folder server.yaml</a>, <a href="examples/shared-folder/client.yaml">shared folder client.yaml</a>, <a href="examples/web-dav/server.yaml">WebDAV server.yaml</a>, <a href="examples/web-dav/client.yaml">WebDAV client.yaml</a>, <a href="examples/s3/server.yaml">S3 server.yaml</a>, and <a href="examples/s3/client.yaml">S3 client.yaml</a>.
</div>
</noscript>

<form id="fv-generator" class="fv-generator" novalidate autocomplete="off">
  <fieldset>
    <legend>Transport</legend>
    <div class="fv-choice-group">
      <div class="fv-choice-row">
        <input type="radio" name="cg-transport" id="cg-transport-file" value="file" checked>
        <label for="cg-transport-file">Shared folder</label>
        <input type="radio" name="cg-transport" id="cg-transport-webdav" value="webdav">
        <label for="cg-transport-webdav">WebDAV</label>
        <input type="radio" name="cg-transport" id="cg-transport-s3" value="s3">
        <label for="cg-transport-s3">S3</label>
      </div>
    </div>
    <p class="fv-hint">Both endpoints must use the same transport, namespace, and storage location.</p>
  </fieldset>

<fieldset>
    <legend>Identity</legend>
    <div class="fv-field">
      <label for="cg-client-id">Shared client UUID</label>
      <div class="fv-uuid-row">
        <input type="text" id="cg-client-id" name="client_id" readonly spellcheck="false">
        <button type="button" id="cg-regenerate-id" class="fv-button fv-button--small">Generate new UUID</button>
      </div>
      <p id="cg-client-id-help" class="fv-hint">Generated with the browser's cryptographic random source. The same UUID is written to <code>client_id</code> on the client and <code>client_ids</code> on the server.</p>
      <p id="cg-client-id-error" class="fv-error" role="alert" hidden></p>
    </div>
  </fieldset>

<fieldset data-cg-transport="file">
    <legend>Shared folder</legend>
    <div class="fv-grid">
      <div class="fv-field">
        <label for="cg-server-directory">Server directory</label>
        <input type="text" id="cg-server-directory" name="server_directory" value="./mailbox" spellcheck="false">
        <p class="fv-hint">Path on the server machine. Each endpoint may use a different local path to the same shared directory.</p>
        <p id="cg-server-directory-error" class="fv-error" role="alert" hidden></p>
      </div>
      <div class="fv-field">
        <label for="cg-client-directory">Client directory</label>
        <input type="text" id="cg-client-directory" name="client_directory" value="./mailbox" spellcheck="false">
        <p class="fv-hint">Path on the client machine. Both processes need read, create, rename, and delete permission.</p>
        <p id="cg-client-directory-error" class="fv-error" role="alert" hidden></p>
      </div>
    </div>
  </fieldset>

<fieldset data-cg-transport="webdav" hidden>
    <legend>WebDAV</legend>
    <div class="fv-grid">
      <div class="fv-field">
        <label for="cg-webdav-endpoint">Collection URL</label>
        <input type="url" id="cg-webdav-endpoint" name="webdav_endpoint" value="https://webdav.example.com/" spellcheck="false">
        <p class="fv-hint">Base URL of an existing collection. Use HTTPS when Basic Auth is enabled; credentials are read from <code>FILEVPN_WEBDAV_USER</code> and <code>FILEVPN_WEBDAV_PASSWORD</code>.</p>
        <p id="cg-webdav-endpoint-error" class="fv-error" role="alert" hidden></p>
      </div>
      <div class="fv-field">
        <label for="cg-webdav-prefix">Namespace prefix</label>
        <input type="text" id="cg-webdav-prefix" name="webdav_prefix" value="filevpn-webdav" spellcheck="false">
        <p class="fv-hint">1–128 ASCII letters, digits, hyphens, or underscores. FileVPN creates a child collection with this name.</p>
        <p id="cg-webdav-prefix-error" class="fv-error" role="alert" hidden></p>
      </div>
    </div>
  </fieldset>

<fieldset data-cg-transport="s3" hidden>
    <legend>S3-compatible storage</legend>
    <div class="fv-grid">
      <div class="fv-field">
        <label for="cg-s3-bucket">Bucket</label>
        <input type="text" id="cg-s3-bucket" name="s3_bucket" value="example-filevpn-bucket" spellcheck="false">
        <p class="fv-hint">Existing bucket. Both endpoints must use the same bucket and namespace.</p>
        <p id="cg-s3-bucket-error" class="fv-error" role="alert" hidden></p>
      </div>
      <div class="fv-field">
        <label for="cg-s3-region">Region</label>
        <input type="text" id="cg-s3-region" name="s3_region" value="us-east-1" spellcheck="false">
        <p class="fv-hint">AWS signing region. Leave empty to use the AWS SDK configuration chain.</p>
        <p id="cg-s3-region-error" class="fv-error" role="alert" hidden></p>
      </div>
      <div class="fv-field">
        <label for="cg-s3-prefix">Namespace prefix</label>
        <input type="text" id="cg-s3-prefix" name="s3_prefix" value="filevpn-s3" spellcheck="false">
        <p class="fv-hint">Use a different prefix for every FileVPN server in the same bucket.</p>
        <p id="cg-s3-prefix-error" class="fv-error" role="alert" hidden></p>
      </div>
      <div class="fv-field">
        <label for="cg-s3-endpoint">Custom endpoint (optional)</label>
        <input type="url" id="cg-s3-endpoint" name="s3_endpoint" value="" placeholder="https://s3.example.com" spellcheck="false">
        <p class="fv-hint">Omit for AWS S3. Use the endpoint reachable from each machine for S3-compatible services.</p>
        <p id="cg-s3-endpoint-error" class="fv-error" role="alert" hidden></p>
      </div>
      <div class="fv-field">
        <label for="cg-s3-path-style">Path-style addressing</label>
        <select id="cg-s3-path-style" name="s3_path_style">
          <option value="auto" selected>Auto (true with a custom endpoint)</option>
          <option value="true">true</option>
          <option value="false">false</option>
        </select>
        <p class="fv-hint">Most S3-compatible services need path-style addressing. AWS S3 with a regional endpoint usually uses virtual-hosted style.</p>
      </div>
    </div>
  </fieldset>

<fieldset>
    <legend>Server destination policy</legend>
    <div class="fv-field">
      <label class="fv-label" for="cg-allow-targets">Allowed destinations (one IP:port per line)</label>
      <textarea id="cg-allow-targets" name="allow_targets" rows="5" spellcheck="false">192.0.2.10:443</textarea>
      <p class="fv-hint">Exact IP and port pairs the server may dial. Use <code>[2001:db8::10]:443</code> for IPv6. Hostnames are resolved by the server and checked against these addresses.</p>
      <p id="cg-allow-targets-error" class="fv-error" role="alert" hidden></p>
      <label class="fv-check" for="cg-allow-all">
        <input type="checkbox" id="cg-allow-all" name="allow_all">
        <span>Allow all destinations instead of an explicit list (<code>allow_all_targets: true</code>). Use only with trusted clients and private storage.</span>
      </label>
      <p id="cg-allow-all-warning" class="fv-warning" hidden>Broad access is enabled. Every TCP destination reachable from the server becomes available to this client.</p>
    </div>
  </fieldset>

<fieldset>
    <legend>Client routing and proxy ports</legend>
    <div class="fv-grid">
      <div class="fv-field">
        <label for="cg-tunnel-targets">Tunnel routing rules (one per line)</label>
        <textarea id="cg-tunnel-targets" name="tunnel_targets" rows="5" spellcheck="false">*.ai.example.com
*.internal.example.com</textarea>
        <p class="fv-hint">Hostnames matching these rules are resolved and tunneled by the server. Other destinations are resolved locally and connect directly unless they match an IP or CIDR rule.</p>
        <div class="fv-rules">
          <strong>Routing rules</strong>
          <ul>
            <li>A DNS name such as <code>app.example.com</code>, or a wildcard <code>*.example.com</code> (subdomains at any depth; add the parent name separately).</li>
            <li>An IP address such as <code>192.0.2.10</code> or <code>2001:db8::10</code>, or a CIDR such as <code>192.0.2.128/25</code>.</li>
            <li>Leave the list empty to tunnel every proxied TCP connection. Non-matching destinations connect directly from the client.</li>
          </ul>
        </div>
        <p id="cg-tunnel-targets-error" class="fv-error" role="alert" hidden></p>
      </div>
      <div class="fv-field">
        <label for="cg-listen">HTTP CONNECT listen address</label>
        <input type="text" id="cg-listen" name="listen" value="127.0.0.1:8181" spellcheck="false">
        <p class="fv-hint">Loopback socket address for HTTP CONNECT. Applications use <code>--proxy http://127.0.0.1:8181</code> or an equivalent setting.</p>
        <p id="cg-listen-error" class="fv-error" role="alert" hidden></p>
      </div>
      <div class="fv-field">
        <label for="cg-socks5-listen">SOCKS5 listen address (optional)</label>
        <input type="text" id="cg-socks5-listen" name="socks5_listen" value="127.0.0.1:1080" spellcheck="false">
        <p class="fv-hint">Leave empty to disable SOCKS5. Use <code>socks5h://127.0.0.1:1080</code> so hostnames are resolved through the tunnel.</p>
        <p id="cg-socks5-listen-error" class="fv-error" role="alert" hidden></p>
      </div>
    </div>
  </fieldset>

<fieldset>
    <legend>Credentials</legend>
    <p id="cg-env-note" class="fv-hint"></p>
    <ul id="cg-env-vars" class="fv-env-list" aria-label="Environment variable names"></ul>
  </fieldset>

<fieldset>
    <legend>Generated configs</legend>
    <div class="fv-preview-grid">
      <div class="fv-preview">
        <div class="fv-preview__header">
          <h3>client.yaml</h3>
          <div class="fv-preview__actions">
            <button type="button" class="fv-button fv-button--small" data-cg-copy="client">Copy client.yaml</button>
            <button type="button" class="fv-button fv-button--small" data-cg-download="client">Download client.yaml</button>
          </div>
        </div>
        <pre><code id="cg-client-yaml" class="language-yaml"></code></pre>
      </div>
      <div class="fv-preview">
        <div class="fv-preview__header">
          <h3>server.yaml</h3>
          <div class="fv-preview__actions">
            <button type="button" class="fv-button fv-button--small" data-cg-copy="server">Copy server.yaml</button>
            <button type="button" class="fv-button fv-button--small" data-cg-download="server">Download server.yaml</button>
          </div>
        </div>
        <pre><code id="cg-server-yaml" class="language-yaml"></code></pre>
      </div>
    </div>
    <p id="cg-status" class="fv-status" role="status" aria-live="polite"></p>
  </fieldset>

<fieldset class="fv-commands">
    <legend>Start and check commands</legend>
    <div class="fv-grid">
      <div class="fv-preview">
        <div class="fv-preview__header">
          <h3>Linux and macOS</h3>
        </div>
        <pre><code id="cg-commands-unix" class="language-sh"></code></pre>
      </div>
      <div class="fv-preview">
        <div class="fv-preview__header">
          <h3>Windows PowerShell</h3>
        </div>
        <pre><code id="cg-commands-windows" class="language-powershell"></code></pre>
      </div>
    </div>
    <p class="fv-hint">Save <code>client.yaml</code> next to the client executable and <code>server.yaml</code> next to the server executable, or pass their paths to <code>--config</code>. Replace the sample destination before testing with <code>curl</code>.</p>
  </fieldset>
</form>

For shared-folder transport, create the shared directory or mount the existing share before running `filevpn check`. On each machine, make sure `directory` points to the same shared storage. If you use the default `./mailbox`, the path is relative to the directory you run FileVPN from.

## What the generated files contain

- **Shared identity.** The same UUID is written as `client_id` in `client.yaml` and `client_ids` in `server.yaml`.
- **Backend settings.** Shared-folder configs use `directory`; WebDAV and S3 configs use `transport` with the same `kind`, `prefix`, and endpoint or bucket on both sides.
- **Explicit server policy.** By default only the `allow_targets` IP:port entries can be dialed. Enable `allow_all_targets` only when broad access is intentional.
- **Routing rules.** `tunnel_targets` stays in `client.yaml` only. An empty list tunnels all proxied connections.
- **No secrets.** Nothing is written for access keys, passwords, or tokens. FileVPN reads credentials from the environment or a private `.env` file as described in the [configuration reference](configuration.md#storage-fields).

## Ready-made YAML examples

The static examples stay available when JavaScript is disabled or when you want to inspect a complete walkthrough:

- [Shared folder setup](examples/shared-folder/index.md) and its [client.yaml](examples/shared-folder/client.yaml) or [server.yaml](examples/shared-folder/server.yaml)
- [WebDAV setup](examples/web-dav/index.md) and its [client.yaml](examples/web-dav/client.yaml) or [server.yaml](examples/web-dav/server.yaml)
- [S3 setup](examples/s3/index.md) and its [client.yaml](examples/s3/client.yaml) or [server.yaml](examples/s3/server.yaml)
