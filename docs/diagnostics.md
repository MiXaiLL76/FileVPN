# Diagnostics

Use `filevpn check` before starting an endpoint and after changing the transport or routing rules. It validates the client or server YAML with the same parser used by the runtime, checks listener and policy rules, resolves credentials, and verifies storage access. It prints only configuration summaries and environment variable names, never secret values, and attempts to remove the temporary file or object it creates. The S3 and WebDAV checks list the storage namespace, write a temporary object, check that it exists, read it back, and delete it.

`filevpn check` does not open a tunneled TCP connection. After it succeeds on both endpoints, start the server and client and use a proxy request such as the `curl` command in the [quick start](index.md#quick-start) to confirm end-to-end connectivity.

## Run the check

The role is inferred from the file: client-only fields such as `listen` or `tunnel_targets` select the client check; `client_ids`, `allow_targets`, `allow_all_targets`, or `use_system_proxy` select the server check.

<div class="fv-tabs">
<div class="fv-tab-labels" role="tablist" aria-label="Command platform">
<input type="radio" name="fv-os-tab" id="fv-os-unix" checked>
<label for="fv-os-unix" role="tab">Linux / macOS</label>
<input type="radio" name="fv-os-tab" id="fv-os-windows">
<label for="fv-os-windows" role="tab">Windows</label>
</div>
<div class="fv-tab-panel" data-fv-tab-panel="unix" role="tabpanel">
<pre><code class="language-sh">./filevpn check --config client.yaml
./filevpn check --config server.yaml
</code></pre>
</div>
<div class="fv-tab-panel" data-fv-tab-panel="windows" role="tabpanel">
<pre><code class="language-powershell">.\filevpn.exe check --config client.yaml
.\filevpn.exe check --config server.yaml
</code></pre>
</div>
</div>

Add `--offline` to validate the YAML, routing rules, listener addresses, and required backend fields without contacting shared storage. This is useful on an air-gapped machine or in CI:

```sh
./filevpn check --config client.yaml --offline
```

## Successful output

A shared-folder client and server with an existing `./mailbox` directory and `tunnel_targets` configured:

```text
$ filevpn check --config client.yaml
filevpn check: client.yaml (client)
config: ok
client_id: 58a22a03-a819-47c6-808b-1aeef34ce24d
proxy: http://127.0.0.1:8181
routing: tunnel *.ai.example.com, *.internal.example.com; other destinations connect directly
storage: ok (file, directory ./mailbox)

$ filevpn check --config server.yaml
filevpn check: server.yaml (server)
config: ok
clients: 1 authorized
policy: allow_all_targets (every destination is permitted)
storage: ok (file, directory ./mailbox)
```

A server with explicit destinations reports the exact list instead:

```text
$ filevpn check --config server.yaml
filevpn check: server.yaml (server)
config: ok
clients: 1 authorized
policy: 1 exact destination(s): 192.0.2.10:443
storage: ok (file, directory ./mailbox)
```

An offline check for S3 or WebDAV confirms the backend fields without making a network request:

```text
$ filevpn check --config client.yaml --offline
filevpn check: client.yaml (client)
config: ok
client_id: 58a22a03-a819-47c6-808b-1aeef34ce24d
proxy: http://127.0.0.1:8181
routing: tunnel *.ai.example.com, *.internal.example.com; other destinations connect directly
storage: skipped (--offline; s3, bucket example-filevpn-bucket, region us-east-1, prefix filevpn-s3-example, path_style false)
```

## Failure output and fixes

The check exits with a non-zero status after printing the stage that failed.

| Symptom in output                                                                 | What to check                                                                                                                                                                                                                  |
| --------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `invalid configuration in client.yaml` or an unknown field                        | Fix the YAML syntax, remove keys that do not belong to the client or server role, and quote wildcards and socket addresses.                                                                                                    |
| `client_id is missing`                                                            | Add a UUID to `client.yaml` or let `filevpn client --config client.yaml` generate one on first start. The same UUID must appear in `client_ids` on the server.                                                                 |
| `proxy listeners must use loopback`                                               | Use `127.0.0.1:port` or `[::1]:port` for `listen`, `socks5_listen`, and `forward.listen`.                                                                                                                                      |
| `shared directory ./mailbox: No such file or directory`                           | Create the shared directory and grant both processes read, create, rename, and delete permission. The check does not create it.                                                                                                |
| `incomplete S3 credentials in process environment`                                | Set both `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY`; add `AWS_SESSION_TOKEN` only together with temporary credentials. Check `.env` for the same pair.                                                                    |
| `storage access (webdav, custom endpoint configured, ...): error sending request` | Confirm both endpoints can reach the HTTPS collection, then verify `FILEVPN_WEBDAV_USER` and `FILEVPN_WEBDAV_PASSWORD` in `.env` or the environment. Use HTTPS with Basic Auth.                                                |
| `storage access (s3, bucket ...)` with a network or HTTP error                    | Confirm the bucket, region, custom endpoint, path-style setting, and namespace prefix match on both endpoints. Provider credentials need list, get, put, and delete permission for the prefix.                                 |
| `storage access (webdav, ...)` with HTTP 401 or 403                               | The collection rejected the request. Supply the username and password together through `FILEVPN_WEBDAV_USER` and `FILEVPN_WEBDAV_PASSWORD`, or through `WEBDAV_USER` and `WEBDAV_PASSWORD`, and verify collection permissions. |

Example of a missing credentials pair:

```text
$ AWS_ACCESS_KEY_ID=only-one filevpn check --config client.yaml
filevpn check: client.yaml (client)
config: ok
client_id: 58a22a03-a819-47c6-808b-1aeef34ce24d
proxy: http://127.0.0.1:8181
routing: tunnel all proxied connections (tunnel_targets is empty)
filevpn: storage access (s3, bucket example-bucket, region us-east-1, prefix filevpn, path_style false): incomplete S3 credentials in process environment: supply both access and secret keys, and a non-empty session token if configured
```

## End-to-end troubleshooting

After `filevpn check` succeeds, use the server and client logs (`server.logs` and `client.logs` by default, or the paths in `log_file`).

| Stage               | What to verify                                                                                                                                                                           |
| ------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Server waiting      | Start the server before the client. Both endpoints must use the same transport, namespace (`directory`, `prefix`), and reach the same storage.                                           |
| Authentication      | The client UUID must be listed in `client_ids` on the server. A rejected UUID means the endpoints were generated or edited separately.                                                   |
| Destination policy  | For hostname rules, the server resolves the destination and checks the resulting IP address and requested port against `allow_targets`. Allow the exact service port, not only the host. |
| DNS on the server   | A hostname in `tunnel_targets` is resolved by the server. Test name resolution from the server machine and add any sign-in or redirect hostnames to `tunnel_targets`.                    |
| TCP on the server   | Confirm the server host can open the destination socket. A policy failure or refused connection appears in the server log and is returned to the proxy client.                           |
| Client routing      | Destinations outside `tunnel_targets` connect directly from the client. Use `socks5h://127.0.0.1:1080` with SOCKS5 so hostnames stay remote; otherwise the client may resolve locally.   |
| Storage permissions | Shared folders need atomic rename and delete permission. S3 needs list, get, put, and delete under the prefix. WebDAV needs `MKCOL`, `PROPFIND`, `HEAD`, `GET`, `PUT`, and `DELETE`.     |

To test a tunneled HTTP endpoint from the client machine, replace the sample hostname with one that matches `tunnel_targets` and is allowed by the server:

```sh
curl -v --proxy http://127.0.0.1:8181 https://app.ai.example.com/
```

`200 Connection Established` confirms that the server opened the destination socket. If the proxy connects but the application fails, inspect the server log for the resolved address and TLS or application-level errors. Remember that FileVPN closes a tunnel after 30 seconds without payload progress in either direction; SSH sessions that need to stay idle should set `ServerAliveInterval 10`.
