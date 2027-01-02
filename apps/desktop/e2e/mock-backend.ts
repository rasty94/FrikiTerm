// Backend falso en memoria. Se inyecta ANTES de que cargue la app y define
// window.__TAURI_INTERNALS__ con el mismo protocolo que el real:
//  - transformCallback(cb) registra window["_<id>"] y devuelve el id numérico;
//  - invoke(cmd, args) recibe los Channel como objetos con `.id` (en el real se serializan a "__CHANNEL__:<id>");
//  - los mensajes de un Channel se entregan llamando a window["_<id>"]({ message, index }).
// Debe ser autocontenida: Playwright la serializa con toString().
export function installBackend(): void {
  const w = window as any;
  const calls: { cmd: string; args: any }[] = [];
  const unhandled: string[] = [];
  const callbacks = new Map<number, (m: any) => void>();
  let nextCb = 1;
  let nextId = 1;
  const indexes = new Map<number, number>();

  const cfg = (name: string, folder: string, extra: any = {}) => ({
    name, host: `${name}.example.com`, port: 22, user: "root", auth: ["agent"], identity_files: [],
    proxy_jump: null, proxy: null, legacy_algorithms: false, term: "xterm-256color", max_auth_attempts: 6,
    connect_timeout_secs: 15, keepalive_secs: 30, log: null,
    terminal: { emulation: "xterm", scrollback: 10000, backspace: "delete", theme: "default", keymap: {} },
    folder, protocol: "ssh",
    serial: { device: "", baud: 115200, data_bits: 8, parity: "none", stop_bits: 1, flow: "none" },
    local_command: null, forwards: [], forward_agent: false, require_strict_kex: true,
    pkcs11_provider: null, gssapi: false, gssapi_delegate: false, ...extra,
  });
  let hosts: any[] = [
    { ...cfg("web-01", "produccion/web"), button_bar: "red", mac: "00:11:22:33:44:55" },
    cfg("web-02", "produccion/web"),
    cfg("db-01", "produccion/db", { port: 2222, user: "admin" }),
    cfg("router-casa", ""),
  ];
  // Valores por defecto de src/lib/settings.ts.
  let settings: unknown = {
    theme: "system", fontFamily: "", fontSize: 13, cursorStyle: "block", cursorBlink: true,
    scrollback: 10000, copyOnSelect: false, rightClick: "menu", confirmClose: true, restoreQuick: false, language: "auto",
    sshTimeout: 15, sshKeepalive: 30, sshKeepaliveMax: 3, sshReconnect: 0, sftpJobs: 2, sftpFiles: 8, sftpRetries: 3, sftpLimit: 0,
  };
  // Entradas OTP en memoria (sin secretos: el mock no guarda claves).
  let otpEntries: any[] = [];
  let snippets = [
    { name: "uptime", command: "uptime" },
    { name: "disco", command: "df -h" },
  ];
  let buttonBars = [
    { name: "sistema", buttons: [{ label: "Uptime", snippet: "uptime", newline: true }, { label: "Disco", snippet: "disco", newline: true }] },
    { name: "red", buttons: [{ label: "Disco", snippet: "disco", newline: true }] },
  ];
  const keys = [
    { path: "/home/e2e/.ssh/id_ed25519.pub", algorithm: "ssh-ed25519", comment: "e2e@laptop", fingerprint: "SHA256:keyFingerprintE2E", encrypted: false },
    { path: "/home/e2e/.ssh/id_rsa.pub", algorithm: "ssh-rsa", comment: "", fingerprint: "SHA256:rsaFingerprintE2E", encrypted: true },
  ];
  const fwd = { id: 1, spec: { kind: "local", bind: "127.0.0.1", port: 8080, host: "intranet", host_port: 80 }, listen: "127.0.0.1:8080", active: true, error: null };
  const e = (name: string, kind: string, size = 0, p?: string) => ({ name, path: p ?? `./${name}`, kind, target: null as string | null, size, mtime: 1700000000, mode: 0o644 });
  const localFs: Record<string, any[]> = {
    "": [e("docs", "dir"), e("notas.txt", "file", 1234), e("foto.png", "file", 204800)],
    docs: [e("informe.pdf", "file", 99999, "./informe.pdf")],
  };
  const remoteFs: Record<string, any[]> = {
    "/": [{ ...e("actual", "symlink", 0, "/actual"), target: "dir" }, e("roto", "symlink", 9, "/roto"), e("var", "dir", 0, "/var"), e("etc", "dir", 0, "/etc"), e("leeme.md", "file", 42, "/leeme.md")],
    "/actual": [e("release.txt", "file", 5, "/actual/release.txt")],
    "/var": [e("log", "dir", 0, "/var/log")],
  };

  const push = (channelId: number, message: any) => {
    const index = indexes.get(channelId) ?? 0;
    indexes.set(channelId, index + 1);
    w["_" + channelId]({ message, index });
  };
  let appChannel: number | null = null;
  let lastOutput: number | undefined;
  let lastEvents: number | undefined;
  let lanDone = () => {};
  const chOf = (c: any) => (typeof c === "object" ? c.id : Number(String(c).replace("__CHANNEL__:", "")));

  const handlers: Record<string, (a: any) => any> = {
    hosts_list: () => ({ hosts, skipped: w.__skipped ?? [] }),
    host_save: ({ host, previousName }) => {
      hosts = hosts.filter((h) => h.name !== (previousName ?? host.name));
      hosts.push(host);
    },
    host_password_set: () => null,
    host_delete: ({ name }) => { hosts = hosts.filter((h) => h.name !== name); },
    hosts_import_ssh_config: () => ({ added: 0, warnings: [] }),
    hosts_import: () => ({ added: 0, warnings: [] }),
    app_subscribe: ({ events }) => { appChannel = chOf(events); },
    prompt_answer: () => null,
    term_open: ({ output, events }) => {
      const id = nextId++;
      const out = chOf(output), ev = chOf(events);
      lastOutput = out;
      setTimeout(() => {
        push(out, new Uint8Array([...("hola https://example.com/doc\r\n")].map((c) => c.charCodeAt(0))).buffer);
        push(ev, { type: "opened", conn: 1, warnings: [], negotiated: "chacha20-poly1305@openssh.com", forwards: [fwd], serial: !!w.__serial });
      }, 50);
      lastEvents = ev;
      if (w.__earlyOutput) {
        push(out, new Uint8Array(w.__earlyOutput).fill(46).buffer);
        return new Promise((r) => setTimeout(() => r(id), 500));
      }
      return id;
    },
    rdp_open: () => 9, rdp_input: () => null, rdp_close: () => null,
  term_write: () => null, term_resize: () => null, term_close: () => null,
  term_ack: () => null,
  term_send_files: () => null, term_send_cancel: () => null,
    host_keys_saved: () => ({ keys: [{ algorithm: "ssh-ed25519", fingerprint: "SHA256:guardada" }], manualLines: [] }),
    host_keys_forget: () => ({ keys: [], manualLines: [] }),
    pick_upload_files: () => ["/home/e2e/Desktop/copia.tar"],
    // Terminan al momento y dejan el fichero en el destino, como haría el servidor.
    xfer_upload_paths: ({ sftp, paths, remoteDir }) => paths.map((p: string) => {
      const id = nextId++;
      const name = p.split("/").pop()!;
      remoteFs[remoteDir].push(e(name, "file", 7, `${remoteDir}${name}`));
      setTimeout(() => push(appChannel, { type: "transfer", sftp, ev: { type: "finished", id, bytes: 7 } }), 50);
      return id;
    }),
    xfer_enqueue: ({ jobs }) => jobs.map(() => nextId++),
    conn_open: () => 1,
    conn_close: () => !w.__connShared,
    sftp_open: () => 7,
    sftp_home: () => w.__sftpHome ?? "/",
    key_install: () => true,
    host_check: ({ name }) => { if (name === "db-01") throw { kind: "network", message: "sin respuesta en 5 s" }; return { ip: "192.0.2.10", ms: 12 }; },
    host_wake: () => null,
    lan_networks: () => [{ name: "en0", network: "192.168.1.0/24" }, { name: "en7", network: "10.0.5.0/24" }],
    lan_mac: ({ ip }) => (ip === "192.168.1.9" ? "00:11:22:33:44:55" : null),
    lan_scan: ({ network, events }) => {
      if (network.startsWith("8.")) throw { kind: "invalid", message: "solo se puede buscar en redes privadas" };
      const ch = chOf(events);
      const hit = (ip: string, port: number, protocol: string, name: string | null, software: string | null) =>
        push(ch, { type: "found", ip, port, protocol, name, software });
      push(ch, { type: "progress", done: 0, total: 508 });
      hit("192.168.1.100", 3389, "rdp", null, null);
      hit("192.168.1.9", 2222, "ssh", "nas.lan", "OpenSSH_9.9");
      push(ch, { type: "progress", done: 160, total: 508 });
      return new Promise<void>((ok) => { lanDone = ok; });
    },
    lan_stop: () => { lanDone(); },
    host_info: () => ({
      os: "Rocky Linux 10.3 (Red Quartz)", root: false, privilege: "sudo", uptimeSecs: 3542400, load: 0.42, cpus: 4, memPct: 61,
      disks: [{ mount: "/", pct: 83, totalKb: 52428800 }, { mount: "/var", pct: 95, totalKb: 104857600 }], pkg: "dnf",
      services: [
        { name: "nginx.service", failed: true, description: "A high performance web server" },
        { name: "sshd.service", failed: false, description: "OpenSSH server daemon" },
        { name: "malo';reboot.service", failed: true, description: "nombre hostil" },
      ],
      ports: [22, 80, 443], engine: "docker", engineError: null,
      containers: [{ name: "web", state: "running", image: "nginx:1.27" }, { name: "viejo", state: "exited", image: "debian:13" }],
    }),
    local_root: () => "/home/e2e/Documents",
    local_pick_root: () => null,
    // Cambio hecho por otro en el servidor, sin que la app lo sepa.
    e2e_remote_add: ({ path, name }) => { remoteFs[path].push(e(name, "file", 1, `${path}/${name}`)); },
    fs_list: ({ fs, path }) => (fs.kind === "local" ? localFs[path] : remoteFs[path]) ?? [],
    fs_rename: () => null,
    keys_list: () => keys,
    snippets_list: () => snippets,
    snippets_save: (a) => { snippets = a.snippets; },
    buttonbars_list: () => buttonBars,
    buttonbars_save: (a) => { buttonBars = a.bars; },
    fwd_list: () => [fwd],
    hosts_meta: () => {
      const now = Math.floor(Date.now() / 1000);
      return {
        "web-01": { lastConnected: now - 60, os: "debian", connectCount: 5 },
        "db-01": { lastConnected: now - 3600, os: "alpine", connectCount: 2 },
        "web-02": { lastConnected: now - 86400, os: "ubuntu", connectCount: 1 },
      };
    },
    otp_list: () => otpEntries,
    otp_add: ({ req }) => {
      // Mismo orden de validación que Rust: etiqueta y periodo; la URI se trocea a mano.
      let label: string, kind: any, digits = 6, algorithm = "sha1", issuer: string | undefined;
      if (req.kind === "uri") {
        const m = /^otpauth:\/\/(totp|hotp)\/([^?]*)\?/.exec(req.uri);
        if (!m) throw { kind: "invalid", message: "no es una URI otpauth://" };
        const label0 = decodeURIComponent(m[2]);
        label = label0.includes(":") ? label0.split(":")[1] : label0;
        issuer = label0.includes(":") ? label0.split(":")[0] : undefined;
        kind = m[1] === "hotp" ? { type: "hotp", counter: 0 } : { type: "totp", period: 30 };
      } else {
        label = req.label.trim();
        issuer = req.issuer?.trim() || undefined;
        digits = req.digits; algorithm = req.algorithm;
        if (!label) throw { kind: "invalid", message: "la etiqueta debe tener entre 1 y 64 caracteres" };
        if (req.period < 1 || req.period > 300) throw { kind: "invalid", message: "el periodo debe estar entre 1 y 300 segundos" };
        kind = { type: "totp", period: req.period };
      }
      const entry = { id: label.toLowerCase().replace(/[^a-z0-9]+/g, "-").replace(/-$/, ""), label, issuer, algorithm, digits, kind };
      otpEntries = [...otpEntries, entry];
      return entry;
    },
    otp_remove: ({ id }) => { otpEntries = otpEntries.filter((e) => e.id !== id); },
    otp_code: ({ id }) => {
      const e = otpEntries.find((x) => x.id === id);
      if (!e) throw { kind: "notfound", message: "entrada no encontrada" };
      if (e.kind.type === "hotp") { e.kind.counter += 1; return { code: "000001", remaining: 0, period: 0 }; }
      return { code: "123456", remaining: 30 - (Math.floor(Date.now() / 1000) % 30), period: 30 };
    },
    settings_get: () => settings,
    set_language: () => undefined,
    settings_save: (a) => { settings = a.settings; },
    open_url: () => null,
    serial_ports: () => [
      { name: "/dev/ttyUSB0", description: "USB" },
      { name: "/dev/ttyS0", description: "" },
    ],
    pick_identity_file: () => "/home/e2e/.ssh/id_ed25519",
    pick_rdp_folder: () => "/home/e2e/compartida",
    term_log_start: ({ id }) => `/home/e2e/.config/friki/logs/sesion-${id}-2026-01-01.log`,
    term_log_stop: () => null,
    reveal_path: () => null,
    "plugin:event|listen": () => nextId++,
    "plugin:event|unlisten": () => null,
    "plugin:app|register_listener": () => null,
    "plugin:app|remove_listener": () => null,
  };

  w.__TAURI_INTERNALS__ = {
    metadata: {
      currentWindow: { label: "main" },
      currentWebview: { windowLabel: "main", label: "main" },
    },
    transformCallback(cb: (m: any) => void, once = false) {
      const id = nextCb++;
      callbacks.set(id, cb);
      w["_" + id] = (m: any) => { if (once) callbacks.delete(id); return cb(m); };
      return id;
    },
    unregisterCallback(id: number) { callbacks.delete(id); delete w["_" + id]; },
    convertFileSrc: (p: string) => p,
    async invoke(cmd: string, args: any = {}) {
      calls.push({ cmd, args: JSON.parse(JSON.stringify(args, (_k, v) => (v && typeof v === "object" && typeof v.id === "number" && "onmessage" in v ? `__CHANNEL__:${v.id}` : v))) });
      const h = handlers[cmd];
      if (!h) { unhandled.push(cmd); throw { kind: "other", message: `comando sin mock: ${cmd}` }; }
      return h(args);
    },
  };

  // Tauri llama a unregisterListener al soltar un listen (p. ej. al salir de SFTP).
  w.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };

  w.__mock = {
    calls, unhandled,
    called: (cmd: string) => calls.filter((c) => c.cmd === cmd),
    emitApp: (ev: any) => push(appChannel!, ev),
    emitTerm: (event: any) => push(lastEvents!, event),
    emitOutput: (bytes: number) => push(lastOutput!, new Uint8Array(bytes).fill(46).buffer),
  };
}
