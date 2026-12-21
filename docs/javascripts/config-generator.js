/*
 * Browser-only FileVPN configuration generator.
 * No values entered in the form leave the browser.
 */

const UUID_PATTERN = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const PREFIX_PATTERN = /^[A-Za-z0-9_-]{1,128}$/;
const BUCKET_PATTERN = /^[a-z0-9][a-z0-9.-]{1,61}[a-z0-9]$/;
const REGION_PATTERN = /^[a-z0-9][a-z0-9-]{0,63}$/;
const IPV4_PATTERN = /^(25[0-5]|2[0-4]\d|1?\d?\d)(\.(25[0-5]|2[0-4]\d|1?\d?\d)){3}$/;

function randomUuid() {
  if (globalThis.crypto && typeof globalThis.crypto.randomUUID === "function") {
    return globalThis.crypto.randomUUID();
  }
  const bytes = new Uint8Array(16);
  if (globalThis.crypto && typeof globalThis.crypto.getRandomValues === "function") {
    globalThis.crypto.getRandomValues(bytes);
  } else {
    for (let i = 0; i < bytes.length; i += 1) {
      bytes[i] = Math.floor(Math.random() * 256);
    }
  }
  bytes[6] = (bytes[6] & 0x0f) | 0x40;
  bytes[8] = (bytes[8] & 0x3f) | 0x80;
  const hex = [...bytes].map((byte) => byte.toString(16).padStart(2, "0")).join("");
  return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
}

function isIPv4(value) {
  return IPV4_PATTERN.test(value);
}

function isIPv6(value) {
  if (!value.includes(":")) return false;
  try {
    const url = new URL(`http://[${value}]/`);
    return url.hostname.startsWith("[") && url.hostname.endsWith("]");
  } catch {
    return false;
  }
}

function isIP(value) {
  return isIPv4(value) || isIPv6(value);
}

function parsePort(value) {
  if (!/^\d{1,5}$/.test(value)) return null;
  const port = Number(value);
  return port >= 1 && port <= 65535 ? port : null;
}

function parseSocketAddr(value) {
  const text = String(value).trim();
  let host;
  let portText;
  if (text.startsWith("[")) {
    const close = text.indexOf("]");
    if (close < 0 || text[close + 1] !== ":") return null;
    host = text.slice(1, close);
    portText = text.slice(close + 2);
    if (!isIPv6(host)) return null;
    host = new URL(`http://[${host}]/`).hostname.slice(1, -1);
  } else {
    const colon = text.lastIndexOf(":");
    if (colon <= 0 || text.indexOf(":") !== colon) return null;
    host = text.slice(0, colon);
    portText = text.slice(colon + 1);
    if (!isIPv4(host)) return null;
  }
  const port = parsePort(portText);
  if (port === null) return null;
  return { host, port };
}

function isLoopbackSocketAddr(value) {
  const parsed = parseSocketAddr(value);
  if (!parsed) return false;
  if (isIPv4(parsed.host)) return parsed.host.startsWith("127.");
  return parsed.host === "::1";
}

function normalizeDnsName(value) {
  const name = value.endsWith(".") ? value.slice(0, -1) : value;
  if (name.length === 0 || name.length > 253) return null;
  const labels = name.split(".");
  for (const label of labels) {
    if (
      label.length < 1 ||
      label.length > 63 ||
      label.startsWith("-") ||
      label.endsWith("-") ||
      !/^[A-Za-z0-9-]+$/.test(label)
    ) {
      return null;
    }
  }
  return name.toLowerCase();
}

function validateTunnelRule(value) {
  if (isIP(value)) return null;
  const slash = value.indexOf("/");
  if (slash >= 0) {
    if (value.indexOf("/", slash + 1) >= 0) {
      return "Use one CIDR prefix such as 192.0.2.0/24 or 2001:db8::/32.";
    }
    const address = value.slice(0, slash);
    const prefixText = value.slice(slash + 1);
    if (!isIP(address) || !/^\d{1,3}$/.test(prefixText)) {
      return "Use an IP address with a CIDR prefix, for example 192.0.2.0/24.";
    }
    const limit = isIPv4(address) ? 32 : 128;
    const prefix = Number(prefixText);
    if (prefix < 0 || prefix > limit) {
      return `CIDR prefix must be between 0 and ${limit}.`;
    }
    return null;
  }
  if (value.startsWith("*.")) {
    if (!normalizeDnsName(value.slice(2))) {
      return "Use a valid DNS name after *. (for example *.example.com).";
    }
    return null;
  }
  if (!normalizeDnsName(value)) {
    return "Enter an IP address, CIDR, DNS name, or *.domain wildcard.";
  }
  return null;
}

function validateEndpoint(value, { httpsOnly = false } = {}) {
  let url;
  try {
    url = new URL(value);
  } catch {
    return "Enter a complete http:// or https:// URL.";
  }
  if (!["http:", "https:"].includes(url.protocol)) {
    return "The endpoint must use http:// or https://.";
  }
  if (httpsOnly && url.protocol !== "https:") {
    return "Use https:// for this endpoint.";
  }
  if (!url.hostname) return "The endpoint must include a host name.";
  if (url.username || url.password) {
    return "Remove embedded credentials from the URL; use environment variables instead.";
  }
  if (url.search || url.hash) {
    return "Remove the query string and fragment from the endpoint URL.";
  }
  return null;
}

function validateBucket(value) {
  if (!value) return "Enter an S3 bucket name.";
  if (!BUCKET_PATTERN.test(value) || value.includes("..") || isIPv4(value)) {
    return "Use 3–63 lowercase letters, digits, dots, or hyphens; the name cannot look like an IP address.";
  }
  return null;
}

function validatePrefix(value) {
  if (!PREFIX_PATTERN.test(value)) {
    return "Use 1–128 ASCII letters, digits, hyphens, or underscores.";
  }
  return null;
}

function parseList(value) {
  return String(value)
    .split(/\r?\n/)
    .map((line) => line.trim())
    .filter(Boolean);
}

function yamlString(value) {
  return JSON.stringify(String(value));
}

function yamlList(key, values) {
  if (!values.length) return [];
  return [`${key}:`, ...values.map((value) => `  - ${yamlString(value)}`)];
}

function transportLines(values, role) {
  const lines = [];
  const sameOnBoth = role === "both";
  if (values.transport === "webdav") {
    lines.push(
      "# Optional Basic Auth: set FILEVPN_WEBDAV_USER and FILEVPN_WEBDAV_PASSWORD in the environment or .env.",
    );
    lines.push("transport:");
    lines.push("  kind: webdav");
    lines.push(`  endpoint: ${yamlString(values.webdavEndpoint)}`);
    lines.push(`  prefix: ${yamlString(values.webdavPrefix)}`);
  } else if (values.transport === "s3") {
    lines.push(
      "# Credentials: set AWS_ACCESS_KEY_ID and AWS_SECRET_ACCESS_KEY in the environment or .env.",
    );
    lines.push(
      "# For temporary AWS credentials also set AWS_SESSION_TOKEN, or omit explicit keys to use the AWS credential chain.",
    );
    lines.push("transport:");
    lines.push("  kind: s3");
    lines.push(`  bucket: ${yamlString(values.s3Bucket)}`);
    if (values.s3Region) {
      lines.push(`  region: ${yamlString(values.s3Region)}`);
    }
    lines.push(`  prefix: ${yamlString(values.s3Prefix)}`);
    if (values.s3Endpoint) {
      lines.push(`  endpoint: ${yamlString(values.s3Endpoint)}`);
    }
    if (values.s3PathStyle !== "auto") {
      lines.push(`  path_style: ${values.s3PathStyle === "true"}`);
    }
  }
  return lines;
}

function generateConfigs(values) {
  const client = [
    "# FileVPN client configuration",
    "# Generated in the browser; secrets are supplied through environment variables or .env.",
    `client_id: ${yamlString(values.clientId)}`,
  ];
  if (values.transport === "file") {
    client.push(`directory: ${yamlString(values.clientDirectory)}`);
  }
  client.push(`listen: ${yamlString(values.listen)}`);
  if (values.socks5Listen) {
    client.push(`socks5_listen: ${yamlString(values.socks5Listen)}`);
  }
  if (values.tunnelTargets.length === 0) {
    client.push(
      "# tunnel_targets is empty/omitted: all proxied TCP connections are sent through the tunnel.",
    );
  } else {
    client.push(...yamlList("tunnel_targets", values.tunnelTargets));
  }
  client.push(...transportLines(values, "client"));

  const server = [
    "# FileVPN server configuration",
    "# Generated in the browser; secrets are supplied through environment variables or .env.",
    "client_ids:",
    `  - ${yamlString(values.clientId)}`,
  ];
  if (values.transport === "file") {
    server.push(`directory: ${yamlString(values.serverDirectory)}`);
  }
  if (values.allowAll) {
    server.push("# Warning: allow_all_targets permits every TCP destination reachable by the server.");
    server.push("allow_all_targets: true");
  } else {
    server.push(...yamlList("allow_targets", values.allowTargets));
  }
  server.push(...transportLines(values, "server"));

  return {
    client: `${client.join("\n")}\n`,
    server: `${server.join("\n")}\n`,
  };
}

function buildCommands(values) {
  const proxyUrl = `http://${values.listen}`;
  const testUrl = "https://app.ai.example.com/";
  const envUnix = [];
  const envWindows = [];
  let envNote = "";
  if (values.transport === "webdav") {
    envNote = "Optional WebDAV Basic Auth (leave unset for anonymous access):";
    envUnix.push('export FILEVPN_WEBDAV_USER="<webdav-user>"');
    envUnix.push('export FILEVPN_WEBDAV_PASSWORD="<webdav-password>"');
    envWindows.push('$env:FILEVPN_WEBDAV_USER = "<webdav-user>"');
    envWindows.push('$env:FILEVPN_WEBDAV_PASSWORD = "<webdav-password>"');
  } else if (values.transport === "s3") {
    envNote = "S3 credentials (or omit them to use the AWS credential chain):";
    envUnix.push('export AWS_ACCESS_KEY_ID="<access-key-id>"');
    envUnix.push('export AWS_SECRET_ACCESS_KEY="<secret-access-key>"');
    envUnix.push("# export AWS_SESSION_TOKEN=\"<session-token>\"  # temporary credentials");
    envWindows.push('$env:AWS_ACCESS_KEY_ID = "<access-key-id>"');
    envWindows.push('$env:AWS_SECRET_ACCESS_KEY = "<secret-access-key>"');
    envWindows.push('# $env:AWS_SESSION_TOKEN = "<session-token>"  # temporary credentials');
  }

  const sharedFolderStep = values.transport === "file"
    ? ["# Before checking, create the shared directory or mount it at the path in directory."]
    : [];

  const unix = [];
  if (envUnix.length) {
    unix.push(`# ${envNote}`, ...envUnix, "");
  }
  unix.push(
    "# On the machine that runs the server",
    ...sharedFolderStep,
    "./filevpn check --config server.yaml",
    "./filevpn server --config server.yaml",
    "",
    "# On the machine that runs the client",
    ...sharedFolderStep,
    "./filevpn check --config client.yaml",
    "./filevpn client --config client.yaml",
    "",
    "# Test through the local proxy from the client machine",
    `curl --proxy ${proxyUrl} ${testUrl}`,
  );

  const windows = [];
  if (envWindows.length) {
    windows.push(`# ${envNote}`, ...envWindows, "");
  }
  windows.push(
    "# In the server terminal",
    ...sharedFolderStep,
    ".\\filevpn.exe check --config server.yaml",
    ".\\filevpn.exe server --config server.yaml",
    "",
    "# In the client terminal",
    ...sharedFolderStep,
    ".\\filevpn.exe check --config client.yaml",
    ".\\filevpn.exe client --config client.yaml",
    "",
    "# Test through the local proxy from the client machine",
    `curl.exe --proxy ${proxyUrl} ${testUrl}`,
  );

  return { unix: `${unix.join("\n")}\n`, windows: `${windows.join("\n")}\n` };
}

function envNames(values) {
  if (values.transport === "webdav") {
    return {
      names: ["FILEVPN_WEBDAV_USER", "FILEVPN_WEBDAV_PASSWORD"],
      note: "WebDAV Basic Auth is optional. Both variables must be set together; use HTTPS with credentials. Credentials may also live in a private .env file next to the YAML file.",
    };
  }
  if (values.transport === "s3") {
    return {
      names: ["AWS_ACCESS_KEY_ID", "AWS_SECRET_ACCESS_KEY", "AWS_SESSION_TOKEN"],
      note: "Supply the access key and secret together. AWS_SESSION_TOKEN is optional and only for temporary credentials. You can also use a private .env file or the AWS SDK credential chain.",
    };
  }
  return {
    names: [],
    note: "Shared-folder transport has no transport credentials. Both endpoints need read, create, rename, and delete permission in the shared directory.",
  };
}

function collectValues(form, reportError) {
  const data = new FormData(form);
  const transport = String(data.get("cg-transport") || "file");
  const values = {
    transport,
    clientId: String(data.get("client_id") || "").trim(),
    serverDirectory: String(data.get("server_directory") || "").trim(),
    clientDirectory: String(data.get("client_directory") || "").trim(),
    webdavEndpoint: String(data.get("webdav_endpoint") || "").trim(),
    webdavPrefix: String(data.get("webdav_prefix") || "").trim(),
    s3Bucket: String(data.get("s3_bucket") || "").trim(),
    s3Region: String(data.get("s3_region") || "").trim(),
    s3Prefix: String(data.get("s3_prefix") || "").trim(),
    s3Endpoint: String(data.get("s3_endpoint") || "").trim(),
    s3PathStyle: String(data.get("s3_path_style") || "auto"),
    allowAll: form.querySelector("#cg-allow-all").checked,
    allowTargets: parseList(form.querySelector("#cg-allow-targets").value),
    tunnelTargets: parseList(form.querySelector("#cg-tunnel-targets").value),
    listen: String(data.get("listen") || "").trim(),
    socks5Listen: String(data.get("socks5_listen") || "").trim(),
  };

  for (const id of [
    "cg-client-id",
    "cg-server-directory",
    "cg-client-directory",
    "cg-webdav-endpoint",
    "cg-webdav-prefix",
    "cg-s3-bucket",
    "cg-s3-region",
    "cg-s3-prefix",
    "cg-s3-endpoint",
    "cg-allow-targets",
    "cg-tunnel-targets",
    "cg-listen",
    "cg-socks5-listen",
  ]) {
    reportError(id, "");
  }

  let valid = true;
  const fail = (id, message) => {
    valid = false;
    reportError(id, message);
  };

  if (!UUID_PATTERN.test(values.clientId)) {
    fail("cg-client-id", "Enter a UUID or generate a new one.");
  }

  if (transport === "file") {
    if (!values.serverDirectory) {
      fail("cg-server-directory", "Enter the server's path to the shared directory.");
    }
    if (!values.clientDirectory) {
      fail("cg-client-directory", "Enter the client's path to the shared directory.");
    }
  } else if (transport === "webdav") {
    const endpointError = validateEndpoint(values.webdavEndpoint);
    if (endpointError) fail("cg-webdav-endpoint", endpointError);
    const prefixError = validatePrefix(values.webdavPrefix);
    if (prefixError) fail("cg-webdav-prefix", prefixError);
  } else if (transport === "s3") {
    const bucketError = validateBucket(values.s3Bucket);
    if (bucketError) fail("cg-s3-bucket", bucketError);
    if (values.s3Region && !REGION_PATTERN.test(values.s3Region)) {
      fail("cg-s3-region", "Use a lowercase AWS region such as us-east-1, or leave it empty.");
    }
    const prefixError = validatePrefix(values.s3Prefix);
    if (prefixError) fail("cg-s3-prefix", prefixError);
    if (values.s3Endpoint) {
      const endpointError = validateEndpoint(values.s3Endpoint);
      if (endpointError) fail("cg-s3-endpoint", endpointError);
    }
  }

  if (!values.allowAll && values.allowTargets.length === 0) {
    fail(
      "cg-allow-targets",
      "Add at least one explicit IP:port destination, or explicitly enable allow_all_targets.",
    );
  } else if (!values.allowAll) {
    const bad = values.allowTargets.find((target) => parseSocketAddr(target) === null);
    if (bad) {
      fail(
        "cg-allow-targets",
        `Invalid destination "${bad}". Use an IP:port pair such as 192.0.2.10:443 or [2001:db8::10]:443.`,
      );
    }
  }

  for (const rule of values.tunnelTargets) {
    const ruleError = validateTunnelRule(rule);
    if (ruleError) {
      fail("cg-tunnel-targets", `Invalid routing rule "${rule}": ${ruleError}`);
      break;
    }
  }

  if (!isLoopbackSocketAddr(values.listen)) {
    fail(
      "cg-listen",
      "Use a loopback socket address such as 127.0.0.1:8181 or [::1]:8181.",
    );
  }
  if (values.socks5Listen) {
    if (!isLoopbackSocketAddr(values.socks5Listen)) {
      fail(
        "cg-socks5-listen",
        "Use a loopback socket address such as 127.0.0.1:1080, or leave this field empty.",
      );
    } else {
      const http = parseSocketAddr(values.listen);
      const socks = parseSocketAddr(values.socks5Listen);
      if (http?.host === socks.host && http.port === socks.port) {
        fail("cg-socks5-listen", "The SOCKS5 listener must use a different address than listen.");
      }
    }
  }

  return { valid, values };
}

function reportFieldError(form, id, message) {
  const field = form.querySelector(`#${id}`);
  const error = form.querySelector(`#${id}-error`);
  if (field) {
    field.setAttribute("aria-invalid", message ? "true" : "false");
    if (message) {
      field.setAttribute("aria-describedby", `${id}-error`);
    }
  }
  if (error) {
    error.textContent = message;
    error.hidden = !message;
  }
}

async function copyText(text) {
  if (navigator.clipboard && window.isSecureContext) {
    try {
      await navigator.clipboard.writeText(text);
      return true;
    } catch {
      // Fall through to the selection-based fallback.
    }
  }
  const area = document.createElement("textarea");
  area.value = text;
  area.setAttribute("readonly", "");
  area.style.position = "fixed";
  area.style.opacity = "0";
  document.body.appendChild(area);
  area.select();
  let copied = false;
  try {
    copied = document.execCommand("copy");
  } catch {
    copied = false;
  }
  area.remove();
  return copied;
}

function downloadYaml(filename, text) {
  const blob = new Blob([text], { type: "application/yaml;charset=utf-8" });
  const url = URL.createObjectURL(blob);
  const link = document.createElement("a");
  link.href = url;
  link.download = filename;
  link.style.display = "none";
  document.body.appendChild(link);
  link.click();
  link.remove();
  setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function initGenerator(doc = document) {
  const form = doc.querySelector("#fv-generator");
  if (!form || form.dataset.fvReady === "true") return;
  form.dataset.fvReady = "true";

  const state = { valid: false, values: null, yaml: { client: "", server: "" } };

  const idInput = form.querySelector("#cg-client-id");
  if (idInput && !idInput.value) {
    idInput.value = randomUuid();
  }

  const query = new URLSearchParams(window.location.search);
  const requestedTransport = query.get("transport");
  if (["file", "webdav", "s3"].includes(requestedTransport)) {
    const radio = form.querySelector(`#cg-transport-${requestedTransport}`);
    if (radio) radio.checked = true;
  }

  const status = form.querySelector("#cg-status");

  function setStatus(message) {
    if (status) status.textContent = message;
  }

  function update() {
    const transportInput = form.querySelector('input[name="cg-transport"]:checked');
    const transport = transportInput ? transportInput.value : "file";
    for (const panel of form.querySelectorAll("[data-cg-transport]")) {
      panel.hidden = panel.dataset.cgTransport !== transport;
    }
    const allowAll = form.querySelector("#cg-allow-all").checked;
    const targetsField = form.querySelector("#cg-allow-targets");
    if (targetsField) {
      targetsField.disabled = allowAll;
      targetsField.closest(".fv-field")?.classList.toggle("fv-field--disabled", allowAll);
    }
    const warning = form.querySelector("#cg-allow-all-warning");
    if (warning) warning.hidden = !allowAll;

    const { valid, values } = collectValues(form, (id, message) =>
      reportFieldError(form, id, message),
    );
    state.valid = valid;
    state.values = values;

    const env = envNames(values);
    const envList = form.querySelector("#cg-env-vars");
    if (envList) {
      envList.replaceChildren(
        ...env.names.map((name) => {
          const item = doc.createElement("li");
          const code = doc.createElement("code");
          code.textContent = name;
          item.appendChild(code);
          return item;
        }),
      );
    }
    const envNote = form.querySelector("#cg-env-note");
    if (envNote) envNote.textContent = env.note;

    const commands = buildCommands(values);
    const unixCommands = form.querySelector("#cg-commands-unix");
    const windowsCommands = form.querySelector("#cg-commands-windows");
    if (unixCommands) unixCommands.textContent = commands.unix;
    if (windowsCommands) windowsCommands.textContent = commands.windows;

    const clientCode = form.querySelector("#cg-client-yaml");
    const serverCode = form.querySelector("#cg-server-yaml");
    for (const button of form.querySelectorAll("[data-cg-copy], [data-cg-download]")) {
      button.disabled = !valid;
    }

    if (!valid) {
      state.yaml = { client: "", server: "" };
      if (clientCode) clientCode.textContent = "# Fix the highlighted fields to generate client.yaml";
      if (serverCode) serverCode.textContent = "# Fix the highlighted fields to generate server.yaml";
      setStatus("Some fields need attention before the configs can be copied or downloaded.");
      return;
    }

    state.yaml = generateConfigs(values);
    if (clientCode) clientCode.textContent = state.yaml.client;
    if (serverCode) serverCode.textContent = state.yaml.server;
    setStatus("client.yaml and server.yaml are up to date. Everything is generated locally in your browser.");
  }

  form.addEventListener("input", update);
  form.addEventListener("change", update);
  form.addEventListener("submit", (event) => event.preventDefault());
  form.addEventListener("click", async (event) => {
    const target = event.target instanceof Element ? event.target.closest("button") : null;
    if (!target) return;
    if (target.id === "cg-regenerate-id") {
      if (idInput) idInput.value = randomUuid();
      update();
      setStatus("Generated a new shared client UUID for both configs.");
      return;
    }
    const copyRole = target.dataset.cgCopy;
    const downloadRole = target.dataset.cgDownload;
    if (downloadRole) {
      if (!state.valid) return;
      downloadYaml(`${downloadRole}.yaml`, state.yaml[downloadRole]);
      setStatus(`Downloaded ${downloadRole}.yaml.`);
      return;
    }
    if (copyRole) {
      if (!state.valid) return;
      const copied = await copyText(state.yaml[copyRole]);
      setStatus(copied ? `Copied ${copyRole}.yaml to the clipboard.` : "Copy failed; select the YAML preview and copy it manually.");
    }
  });

  update();
}

function start() {
  if (window.document$ && typeof window.document$.subscribe === "function") {
    window.document$.subscribe((doc) => {
      initGenerator(doc instanceof Document ? doc : document);
    });
  } else if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", () => initGenerator(document));
  } else {
    initGenerator(document);
  }
}

if (typeof window !== "undefined" && typeof document !== "undefined") {
  start();
}

export {
  buildCommands,
  envNames,
  generateConfigs,
  isLoopbackSocketAddr,
  parseSocketAddr,
  randomUuid,
  validateBucket,
  validateEndpoint,
  validatePrefix,
  validateTunnelRule,
};
