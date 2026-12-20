# HTTP CONNECT through S3

Run the FileVPN client on the host and the server in a VPN-connected VM. Both endpoints exchange session frames through a private S3 bucket. The client listens on `127.0.0.1:8181`. The server resolves hostnames that match `tunnel_targets` and opens their TCP connections from the VM. The client opens other proxied connections directly from the host.

## Set up the bucket

1. Copy [server.yaml](server.yaml) to the VM and [client.yaml](client.yaml) to the host. Use the same FileVPN build on both machines.
2. Set `transport.bucket`, `transport.region`, and `transport.prefix` for your existing bucket in both files. Use one FileVPN server per prefix.
3. Configure S3 credentials on each machine using one of the methods below. Both identities need to list the session prefix and read, create, and delete its objects.
4. Replace the sample domains in `tunnel_targets`. Include any separate sign-in domains that also need the VPN route. Use the same `client_id` on both endpoints.

The sample uses `allow_all_targets: true`, so the authorized client can request any TCP destination reachable from the VM. Use private storage and trusted clients. To restrict destinations to specific IP and port pairs, use the [server policy settings](../../configuration.md#server-fields).

For an S3-compatible service, add `endpoint` and `path_style` under `transport` in both files. Use the endpoint reachable from each machine, and keep the bucket and prefix identical:

```yaml
transport:
  kind: s3
  endpoint: "https://s3.example.com"
  bucket: example-filevpn-bucket
  region: us-east-1
  prefix: filevpn-s3-example
  path_style: true
```

Set `region` and `path_style` as required by your provider.

## Configure credentials

Supply the access key and secret together through any one of the methods below. FileVPN uses the first credential set it finds in this order: YAML, process environment, `.env`, and the AWS SDK credential chain. Keep files containing real keys private and outside version control.

### Option 1: Use a .env file

Put a private `.env` next to `server.yaml` in the VM and next to `client.yaml` on the host. FileVPN reads it at startup:

```dotenv
AWS_ACCESS_KEY_ID=your-access-key
AWS_SECRET_ACCESS_KEY=your-secret-key
```

For temporary AWS credentials, include `AWS_SESSION_TOKEN`. An existing RustFS `.env` can use `RUSTFS_ACCESS_KEY` and `RUSTFS_SECRET_KEY` in place of the AWS names. If there is no `.env` beside the YAML, FileVPN looks in its working directory.

### Option 2: Use a private YAML file

Add the keys to the existing `transport` block:

```yaml
transport:
  kind: s3
  bucket: example-filevpn-bucket
  region: us-east-1
  prefix: filevpn-s3-example
  access_key_id: "your-access-key"
  secret_access_key: "your-secret-key"
```

For temporary credentials in YAML, add `session_token` to the same block.

### Option 3: Use the process environment or AWS SDK credential chain

Set `AWS_ACCESS_KEY_ID` and `AWS_SECRET_ACCESS_KEY` in the environment that starts FileVPN. For temporary credentials, include `AWS_SESSION_TOKEN`. To use an AWS profile or workload role instead, leave the explicit credential fields and variables absent.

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
