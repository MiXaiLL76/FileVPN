/* Homepage scenario and transport chooser. */

const SCENARIOS = {
  proxy: {
    label: "Application proxy",
    app: ["TCP application", "Browser, curl, or any HTTP/SOCKS client"],
    client: ["FileVPN client", "Local HTTP CONNECT and SOCKS5 proxy"],
    server: ["FileVPN server", "Exit in the remote network"],
    target: ["Allowed destination", "Resolved and dialed by the server"],
    description:
      "Point an application at the local HTTP CONNECT or SOCKS5 listener. Matching tunnel_targets go through the server; other destinations can connect directly from the client.",
  },
  ssh: {
    label: "SSH and ProxyJump",
    app: ["OpenSSH client", "ProxyCommand or ProxyJump through SOCKS5"],
    client: ["FileVPN client", "Local SOCKS5 proxy for SSH"],
    server: ["FileVPN server", "Exit allowed to reach SSH host"],
    target: ["SSH host or bastion", "Exact IP:port allowed on the server"],
    description:
      "Route SSH or a bastion connection through the tunnel while keeping server policy limited to the SSH host and port. Port forwarding and ProxyJump work on top of the same route.",
  },
  forward: {
    label: "Fixed TCP forward",
    app: ["Local TCP client", "Connects to a loopback forward port"],
    client: ["FileVPN client", "Fixed forward to one destination"],
    server: ["FileVPN server", "Dials the fixed destination"],
    target: ["TCP service", "Exact destination allowed on the server"],
    description:
      "Expose one local loopback port that always forwards a single TCP destination through the tunnel, without configuring a proxy in the application.",
  },
};

const TRANSPORTS = {
  file: {
    label: "Shared folder",
    title: "Shared folder",
    detail: "Directory or network share with atomic rename",
    description:
      "Both endpoints read and write session frames in the same directory. Create a mailbox directory and grant both processes read, create, rename, and delete permission.",
    guide: "examples/shared-folder/",
    guideText: "Shared-folder walkthrough",
  },
  webdav: {
    label: "WebDAV",
    title: "WebDAV",
    detail: "HTTPS collection, optional Basic Auth",
    description:
      "Use an existing HTTPS WebDAV collection and a namespace prefix. Credentials come from FILEVPN_WEBDAV_USER and FILEVPN_WEBDAV_PASSWORD in the environment or a private .env file.",
    guide: "examples/web-dav/",
    guideText: "WebDAV walkthrough",
  },
  s3: {
    label: "S3",
    title: "S3",
    detail: "Bucket and prefix, static keys or AWS chain",
    description:
      "Use an existing S3 bucket with one namespace prefix per FileVPN server. Supply static keys through environment variables or .env, or use the AWS SDK credential chain.",
    guide: "examples/s3/",
    guideText: "S3 walkthrough",
  },
};

function initHome(doc = document) {
  const root = doc.querySelector("[data-fv-home]");
  if (!root || root.dataset.fvReady === "true") return;
  root.dataset.fvReady = "true";

  const text = (selector, value) => {
    const node = root.querySelector(selector);
    if (node) node.textContent = value;
  };

  function update() {
    const scenarioInput = root.querySelector('input[name="fv-scenario"]:checked');
    const transportInput = root.querySelector('input[name="fv-transport"]:checked');
    const scenarioKey = scenarioInput ? scenarioInput.value : "proxy";
    const transportKey = transportInput ? transportInput.value : "file";
    const scenario = SCENARIOS[scenarioKey] || SCENARIOS.proxy;
    const transport = TRANSPORTS[transportKey] || TRANSPORTS.file;

    text("[data-fv-scenario-label]", scenario.label);
    text("[data-fv-transport-label]", transport.label);
    text("[data-fv-scenario-description]", scenario.description);
    text("[data-fv-transport-description]", transport.description);

    text("[data-fv-node-app] strong", scenario.app[0]);
    text("[data-fv-node-app] span", scenario.app[1]);
    text("[data-fv-node-client] strong", scenario.client[0]);
    text("[data-fv-node-client] span", scenario.client[1]);
    text("[data-fv-node-store] strong", transport.title);
    text("[data-fv-node-store] span", transport.detail);
    text("[data-fv-node-server] strong", scenario.server[0]);
    text("[data-fv-node-server] span", scenario.server[1]);
    text("[data-fv-node-target] strong", scenario.target[0]);
    text("[data-fv-node-target] span", scenario.target[1]);

    const diagram = root.querySelector("[data-fv-diagram]");
    if (diagram) {
      diagram.setAttribute(
        "aria-label",
        `${scenario.label} traffic path through a ${transport.label} storage backend`,
      );
    }

    const generatorLink = root.querySelector("[data-fv-open-generator]");
    if (generatorLink) {
      generatorLink.href = `generator/?transport=${encodeURIComponent(transportKey)}`;
    }
    const guideLink = root.querySelector("[data-fv-guide-link]");
    if (guideLink) {
      guideLink.href = transport.guide;
      guideLink.textContent = transport.guideText;
    }
  }

  root.addEventListener("change", (event) => {
    if (event.target instanceof HTMLInputElement && event.target.type === "radio") {
      update();
    }
  });
  update();
}

function start() {
  if (window.document$ && typeof window.document$.subscribe === "function") {
    window.document$.subscribe((doc) => {
      initHome(doc instanceof Document ? doc : document);
    });
  } else if (document.readyState === "loading") {
    document.addEventListener("DOMContentLoaded", () => initHome(document));
  } else {
    initHome(document);
  }
}

if (typeof window !== "undefined" && typeof document !== "undefined") {
  start();
}

export { SCENARIOS, TRANSPORTS, initHome };
