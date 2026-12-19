<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { hostSave, otpList, pickIdentityFile, serialPorts } from "../lib/api";
  import type {
    BackspaceMode, Emulation, FlowControl, Forward, Parity, Protocol, RdpQuality, RevocationMode, SerialPortInfo,
    SessionConfig,
  } from "../lib/types";
  import type { OtpEntry } from "../lib/types";
  import { defaultSession, errMsg } from "../lib/session";
  import { normFolder } from "../lib/folderTree";
  import { app, toast } from "../lib/state.svelte";
  import {
    BAUD_RATES, DATA_BITS, STOP_BITS, hasErrors, isPort, parseIdentityText, validateForward, validateSession,
    type HostErrors,
  } from "../lib/hostForm";
  import { withOtpLink } from "../lib/otp-logic";
  import Icon from "./Icon.svelte";
  import { isAndroid } from "../lib/shortcuts";

  // Un host serie ya guardado sigue mostrando su protocolo para no perderlo al editar.
  const android = isAndroid();

  let {
    host,
    folders,
    sesiones,
    onclose,
    onsaved,
    ondelete,
  }: {
    host: SessionConfig | null;
    folders: string[];
    /** Todas las sesiones guardadas: de ellas se elige la plantilla (menos esta). */
    sesiones: SessionConfig[];
    onclose: () => void;
    onsaved: () => void;
    ondelete?: (h: SessionConfig) => void;
  } = $props();

  type Section = "general" | "auth" | "terminal" | "forwards" | "serial";
  const SECTIONS: [Section, string][] = [
    ["general", "General"],
    ["auth", "Autenticación"],
    ["terminal", "Terminal"],
    ["forwards", "Redirecciones"],
    ["serial", "Serie"],
  ];
  // Sin tn3270: el backend no lo admite en el escritorio.
  const PROTOCOLS: Protocol[] = ["ssh", "telnet", "telnet-tls", "raw", "serial", "local-shell", "rdp"];
  // Android no incluye RDP (el backend lo rechaza): solo se muestra si el host ya lo era.
  const RDP_QUALITIES: [RdpQuality, string][] = [
    ["auto", "Automático (mide y ajusta)"],
    ["high", "Alta (color de 32 bits, RemoteFX, 60 fps)"],
    ["medium", "Media (color de 16 bits, RemoteFX, 30 fps)"],
    ["low", "Baja (16 bits, sin RemoteFX ni adornos, 15 fps)"],
  ];
  const PROTOCOL_LABELS: Record<string, string> = {
    ssh: "SSH",
    telnet: "Telnet",
    "telnet-tls": "Telnet TLS",
    raw: "RAW",
    serial: "Puerto serie",
    "local-shell": "Shell local",
    rdp: "RDP (Windows)",
  };
  const EMULATIONS: Emulation[] = ["xterm", "vt100", "vt220", "linux", "ansi", "sco-ansi", "wyse50", "wyse60", "tvi910", "tvi925"];
  const BACKSPACE: BackspaceMode[] = ["delete", "ctrl-h"];
  // Etiquetas WHATWG que acepta friki-core (`encoding_for`); el backend vuelve a validarlas.
  const CHARSETS: [string, string][] = [
    ["utf-8", "UTF-8"], ["iso-8859-1", "Latin-1 (ISO-8859-1)"], ["iso-8859-15", "Latin-9 (ISO-8859-15)"],
    ["windows-1252", "Windows-1252"], ["ibm866", "CP866 (ibm866)"], ["koi8-r", "KOI8-R"],
    ["shift_jis", "Shift_JIS"], ["gbk", "GBK"], ["big5", "Big5"], ["euc-kr", "EUC-KR"],
    ["cp437", "CP437 (IBM PC)"],
  ];
  const PARITY: Parity[] = ["none", "odd", "even"];
  const FLOW: FlowControl[] = ["none", "software", "hardware"];

  // Borrador: el host original no cambia hasta que se guarda.
  // untrack: se copia una vez al abrir; cambios posteriores del prop no reescriben el borrador.
  const originalName = untrack(() => host?.name ?? null);
  const start: SessionConfig = untrack(() =>
    host ? { rdp_quality: "auto" as RdpQuality, rdp_clipboard: true, keepalive_max: 3, reconnect_attempts: 0, ...structuredClone($state.snapshot(host)) } : defaultSession({ host: "" }),
  );
  let draft = $state(start);

  interface FwdRow {
    kind: Forward["kind"];
    bind: string;
    port: number;
    host: string;
    host_port: number;
  }
  const toRow = (f: Forward): FwdRow => ({
    kind: f.kind,
    bind: f.bind,
    port: f.port,
    host: "host" in f ? f.host : "",
    host_port: "host_port" in f ? f.host_port : 0,
  });
  const fromRow = (r: FwdRow): Forward =>
    r.kind === "dynamic"
      ? { kind: "dynamic", bind: r.bind, port: r.port }
      : { kind: r.kind, bind: r.bind, port: r.port, host: r.host, host_port: r.host_port };

  let section = $state<Section>("general");
  let ids = $state<string[]>([...start.identity_files]);
  let fwd = $state(start.forwards.map(toRow));
  let logPath = $state(start.log?.path ?? "");
  let logAppend = $state(start.log?.append ?? true);
  let logInput = $state(start.log?.log_input ?? false);
  let error = $state("");
  let saving = $state(false);
  let ports = $state<SerialPortInfo[]>([]);
  let portsError = $state("");
  // OTP (MFA): entradas sin secretos y el enlace del host. Una entrada borrada sigue visible para no perderla.
  let otpEntries = $state<OtpEntry[]>([]);
  let otpEntry = $state(start.otp?.entry ?? "");
  let otpPrompt = $state(start.otp?.prompt ?? "");
  // Revocación TLS (solo Telnet TLS): el modo y las rutas de CRL, una por línea.
  let revMode = $state<RevocationMode>(start.tls_revocation?.mode ?? "off");
  let crlText = $state((start.tls_revocation?.crl_files ?? []).join("\n"));
  const otpOptions = $derived.by((): OtpEntry[] => {
    if (!otpEntry || otpEntries.some((o) => o.id === otpEntry)) return otpEntries;
    return [{ id: otpEntry, label: `${otpEntry} (no encontrada)`, algorithm: "sha1", digits: 6, kind: { type: "totp", period: 30 } }, ...otpEntries];
  });
  onMount(() => {
    otpList()
      .then((l) => (otpEntries = l))
      .catch((e) => toast(errMsg(e)));
  });

  const isSsh = $derived(draft.protocol === "ssh");
  const isSerial = $derived(draft.protocol === "serial");
  const isLocal = $derived(draft.protocol === "local-shell");
  const isRdp = $derived(draft.protocol === "rdp");
  const isTelnetTls = $derived(draft.protocol === "telnet-tls");
  // Bastiones posibles para RDP: las sesiones SSH guardadas.
  const sshHosts = $derived(app.hosts.filter((h) => h.protocol === "ssh"));
  const isNet = $derived(!isSerial && !isLocal);
  // Cambiar a/desde RDP lleva el puerto por defecto (22 <-> 3389) solo si no se había tocado.
  function onProtocol() {
    if (draft.protocol === "rdp" && draft.port === 22) draft.port = 3389;
    else if (draft.protocol !== "rdp" && draft.port === 3389) draft.port = 22;
  }

  // Pestañas según el protocolo; si la activa desaparece (cambió el protocolo), vuelve a General.
  const sections = $derived(
    SECTIONS.filter(([id]) => (id === "auth" || id === "forwards" ? isSsh : id === "serial" ? isSerial : id === "terminal" ? !isRdp : true)),
  );
  const current = $derived(sections.some(([id]) => id === section) ? section : "general");

  // Lo que se guardaría: mismas normalizaciones que antes (nombre y host recortados, ruta de log, etc.).
  const candidate = $derived.by((): SessionConfig => {
    const d = $state.snapshot(draft) as SessionConfig;
    const base: SessionConfig = {
      ...d,
      name: d.name.trim(),
      host: d.host.trim(),
      port: isNet || isPort(d.port) ? d.port : 22,
      user: isSsh || isRdp ? d.user?.trim() || null : null,
      folder: normFolder(d.folder),
      local_command: isLocal ? d.local_command?.trim() || null : null,
      identity_files: isSsh ? parseIdentityText(ids.join("\n")) : [],
      forwards: isSsh ? fwd.map(fromRow) : [],
      log: logPath.trim() ? { path: logPath.trim(), append: logAppend, log_input: logInput } : null,
      button_bar: d.button_bar || null,
      tls_revocation: isTelnetTls
        ? { mode: revMode, crl_files: parseIdentityText(crlText) }
        : { mode: "off", crl_files: [] },
      template: d.template || null,
      is_template: !!d.is_template,
    };
    return isSsh ? withOtpLink(base, otpEntry, otpPrompt) : withOtpLink(base, "", "");
  });
  const errors: HostErrors = $derived(validateSession(candidate));
  const valid = $derived(!hasErrors(errors));

  // Pestañas con algún campo inválido (para marcarlas aunque no estén activas).
  const bad: Record<Section, boolean> = $derived({
    general: !!(errors.name || errors.host || errors.port || errors.crl),
    auth: false,
    terminal: false,
    forwards: !!errors.forwards,
    serial: !!(errors.device || errors.baud || errors.dataBits || errors.stopBits),
  });

  // Puertos serie: se piden solo cuando el protocolo es serie.
  let portsAsked = false;
  $effect(() => {
    if (isSerial && !portsAsked) {
      portsAsked = true;
      serialPorts()
        .then((p) => (ports = p))
        .catch((e) => (portsError = errMsg(e)));
    }
  });
  // Un dispositivo guardado que ya no aparece sigue en la lista para no perderlo al guardar.
  const portOptions = $derived.by((): SerialPortInfo[] => {
    const cur = draft.serial.device;
    if (!cur || ports.some((p) => p.name === cur)) return ports;
    return [{ name: cur, description: "no detectado ahora" }, ...ports];
  });

  function addForward() {
    fwd.push({ kind: "local", bind: "127.0.0.1", port: 2222, host: "localhost", host_port: 22 });
  }

  async function pickKey() {
    try {
      const p = await pickIdentityFile();
      if (p && !ids.includes(p)) ids.push(p);
    } catch (e) {
      toast(errMsg(e));
    }
  }

  async function save(e: SubmitEvent) {
    e.preventDefault();
    if (!valid || saving) return;
    saving = true;
    error = "";
    try {
      await hostSave(candidate, originalName);
      toast("Host guardado", "info");
      onsaved();
    } catch (err) {
      error = errMsg(err);
    } finally {
      saving = false;
    }
  }
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && onclose()} />

{#snippet fe(msg: string | undefined)}
  {#if msg}<span class="fe">{msg}</span>{/if}
{/snippet}

<div class="scrim" onclick={onclose} role="presentation"></div>
<div class="drawer" role="dialog" aria-modal="true" aria-labelledby="hf-title">
  <header>
    <div>
      <h2 id="hf-title">{host ? "Editar host" : "Nuevo host"}</h2>
      {#if host}<p class="sub">{host.name}</p>{/if}
    </div>
    <button class="icon-btn" aria-label="Cerrar" title="Cerrar (Esc)" onclick={onclose}><Icon name="x" /></button>
  </header>

  <div class="tabs" role="tablist">
    {#each sections as [id, label] (id)}
      <button
        role="tab"
        class:on={current === id}
        class:bad={bad[id]}
        aria-selected={current === id}
        aria-controls="hf-panel"
        onclick={() => (section = id)}
      >{label}</button>
    {/each}
  </div>

  <form onsubmit={save} novalidate>
    <div class="body" role="tabpanel" id="hf-panel">
      {#if current === "general"}
        <div class="row2">
          <div class="f">
            <label>Nombre <input bind:value={draft.name} required autocomplete="off" aria-invalid={errors.name ? "true" : undefined} /></label>
            {@render fe(errors.name)}
          </div>
          <div class="f">
            <label>Protocolo
              <select bind:value={draft.protocol} onchange={onProtocol}>
                {#each PROTOCOLS.filter((p) => (p !== "serial" && p !== "rdp") || !android || draft.protocol === p) as p (p)}<option value={p}>{PROTOCOL_LABELS[p]}</option>{/each}
              </select>
            </label>
          </div>
        </div>

        {#if isNet}
          <div class="row2 host-row">
            <div class="f">
              <label>Host <input bind:value={draft.host} required autocomplete="off" aria-invalid={errors.host ? "true" : undefined} /></label>
              {@render fe(errors.host)}
            </div>
            <div class="f">
              <label>Puerto <input type="number" min="1" max="65535" bind:value={draft.port} aria-invalid={errors.port ? "true" : undefined} /></label>
              {@render fe(errors.port)}
            </div>
          </div>
        {/if}

        {#if isRdp}
          <label>Usuario <input bind:value={draft.user} autocomplete="off" placeholder="usuario, DOMINIO\usuario o usuario@dominio" /></label>
          <label>Rendimiento
            <select bind:value={draft.rdp_quality}>
              {#each RDP_QUALITIES as [q, label] (q)}<option value={q}>{label}</option>{/each}
            </select>
          </label>
          <label class="check"><input type="checkbox" bind:checked={draft.rdp_clipboard} /> Compartir el portapapeles de texto con el servidor</label>
          <label>Llegar por (bastión SSH)
            <select bind:value={draft.rdp_via}>
              <option value={null}>Directo (sin bastión)</option>
              {#if draft.rdp_via && !sshHosts.some((h) => h.name === draft.rdp_via)}
                <option value={draft.rdp_via}>{draft.rdp_via} (no encontrada)</option>
              {/if}
              {#each sshHosts as h (h.name)}<option value={h.name}>{h.name}</option>{/each}
            </select>
          </label>
          <p class="hint">Conexión con NLA (CredSSP) obligatoria. La contraseña no se guarda en el fichero: se pide al conectar (y se puede recordar en el llavero). El certificado del servidor se confirma por huella la primera vez. La calidad de color y los efectos se negocian al conectar; el resto se ajusta en vivo.</p>
        {/if}

        {#if isLocal}
          <label>Comando local (opcional) <input bind:value={draft.local_command} placeholder="Por defecto: el shell del usuario" /></label>
        {/if}

        {#if app.buttonBars.length > 0 || draft.button_bar}
          <label>Barra de botones
            <select bind:value={draft.button_bar}>
              <option value={null}>La última usada</option>
              {#if draft.button_bar && !app.buttonBars.some((b) => b.name === draft.button_bar)}
                <option value={draft.button_bar}>{draft.button_bar} (no encontrada)</option>
              {/if}
              {#each app.buttonBars as b (b.name)}<option value={b.name}>{b.name}</option>{/each}
            </select>
          </label>
        {/if}

        {#if isTelnetTls}
          <label>Revocación de certificados (CRL)
            <select bind:value={revMode} aria-describedby="crl-help" aria-invalid={errors.crl ? "true" : undefined}>
              <option value="off">Desactivada</option>
              <option value="soft">Flexible («soft»)</option>
              <option value="strict">Estricta («strict»)</option>
            </select>
          </label>
          <label>Ficheros CRL (PEM o DER, uno por línea)
            <textarea rows="3" bind:value={crlText} placeholder="/ruta/a/ca.crl" autocomplete="off" aria-describedby="crl-help"></textarea>
          </label>
          <p id="crl-help" class="hint">soft acepta lo que ninguna CRL cubre, con aviso; strict lo rechaza.</p>
          {@render fe(errors.crl)}
        {/if}

        <label>Carpeta
          <input list="hf-folders" bind:value={draft.folder} placeholder="produccion/web" autocomplete="off" />
        </label>
        <datalist id="hf-folders">
          {#each folders as f (f)}<option value={f}></option>{/each}
        </datalist>

        <label>Plantilla
          <select bind:value={draft.template}>
            <option value="">Ninguna</option>
            {#each sesiones.filter((h) => h.name !== originalName) as h (h.name)}<option value={h.name}>{h.name}{h.is_template ? " (plantilla)" : ""}</option>{/each}
          </select>
        </label>
        <label class="check"><input type="checkbox" bind:checked={draft.is_template} /> Es plantilla (solo para listados y selectores)</label>

        {#if isSsh}
          <label>ProxyJump <input bind:value={draft.proxy_jump} placeholder="usuario@salto" autocomplete="off" /></label>
          <label>Proxy de salida <input bind:value={draft.proxy} placeholder="http://host:3128 o socks5://host:1080" autocomplete="off" /></label>
          <div class="row2">
            <div class="f">
              <label>Timeout (s) <input type="number" min="1" bind:value={draft.connect_timeout_secs} aria-invalid={errors.timeout ? "true" : undefined} /></label>
              {@render fe(errors.timeout)}
            </div>
            <div class="f">
              <label>Keepalive (s) <input type="number" min="0" bind:value={draft.keepalive_secs} aria-invalid={errors.keepalive ? "true" : undefined} /></label>
              {@render fe(errors.keepalive)}
            </div>
          </div>
          <div class="row2">
            <div class="f">
              <label>Keepalives sin respuesta <input type="number" min="1" bind:value={draft.keepalive_max} aria-invalid={errors.keepaliveMax ? "true" : undefined} /></label>
              {@render fe(errors.keepaliveMax)}
            </div>
            <div class="f">
              <label>Reconexión (intentos, 0 = no) <input type="number" min="0" bind:value={draft.reconnect_attempts} aria-invalid={errors.reconnect ? "true" : undefined} /></label>
              {@render fe(errors.reconnect)}
            </div>
          </div>
        {/if}
      {:else if current === "auth"}
        <label>Usuario <input bind:value={draft.user} autocomplete="off" placeholder="Por defecto: el de la sesión" /></label>

        <div class="f" role="group" aria-label="Archivos de identidad">
          <span class="lbl">Archivos de identidad</span>
          {#each ids as _, i (i)}
            <div class="id-row">
              <input bind:value={ids[i]} aria-label="Archivo de identidad {i + 1}" placeholder="~/.ssh/id_ed25519" autocomplete="off" />
              <button type="button" class="icon-btn danger-hover" aria-label="Quitar archivo {i + 1}" title="Quitar" onclick={() => ids.splice(i, 1)}><Icon name="x" /></button>
            </div>
          {:else}
            <p class="hint">Ninguno: se usan el agente SSH y las claves por defecto.</p>
          {/each}
          <div class="actions-row">
            <button type="button" class="add" onclick={pickKey}><Icon name="folder" />Elegir archivo…</button>
            <button type="button" class="add" onclick={() => ids.push("")}><Icon name="plus" />Escribir ruta</button>
          </div>
        </div>

        <div class="row2">
          <label>Intentos de autenticación <input type="number" min="1" bind:value={draft.max_auth_attempts} aria-invalid={errors.maxAuth ? "true" : undefined} /></label>
          <label>PKCS#11 provider <input bind:value={draft.pkcs11_provider} autocomplete="off" /></label>
        </div>
        {@render fe(errors.maxAuth)}
        <label>OTP (MFA)
          <select bind:value={otpEntry} aria-describedby={otpEntry ? "otp-help" : undefined}>
            <option value="">Ninguno</option>
            {#each otpOptions as o (o.id)}
              <option value={o.id}>{o.issuer ? `${o.issuer} · ` : ""}{o.label}</option>
            {/each}
          </select>
        </label>
        {#if otpEntry}
          <label>Texto del prompt
            <input bind:value={otpPrompt} placeholder="code" autocomplete="off" aria-describedby="otp-help" />
          </label>
          <p id="otp-help" class="hint">Se responde automáticamente la pregunta del servidor que contenga este texto.</p>
        {/if}
        <fieldset class="opts">
          <legend>Opciones SSH</legend>
          <label class="check"><input type="checkbox" bind:checked={draft.forward_agent} /> Reenviar agente SSH</label>
          {#if !android}
            <label class="check" title="No confiable (como ssh -X): el servidor remoto podrá ver tu pantalla y teclado mientras dure la sesión. Requiere un servidor X local (XQuartz, XWayland...)."><input type="checkbox" bind:checked={draft.forward_x11} /> Reenviar X11 (no confiable)</label>
          {/if}
          <label class="check"><input type="checkbox" bind:checked={draft.require_strict_kex} /> Exigir strict KEX</label>
          <label class="check"><input type="checkbox" bind:checked={draft.gssapi} /> GSSAPI</label>
          <label class="check"><input type="checkbox" bind:checked={draft.gssapi_delegate} /> Delegar credenciales GSSAPI</label>
          <label class="check"><input type="checkbox" bind:checked={draft.legacy_algorithms} /> Algoritmos legacy</label>
        </fieldset>
        <p class="hint">Las contraseñas nunca se guardan: se piden al conectar.</p>
      {:else if current === "terminal"}
        <label>TERM <input bind:value={draft.term} /></label>
        <label>Juego de caracteres
          <select bind:value={draft.encoding}>
            {#each CHARSETS as [v, l] (v)}<option value={v}>{l}</option>{/each}
          </select>
        </label>
        <div class="row2">
          <label>Emulación
            <select bind:value={draft.terminal.emulation}>
              {#each EMULATIONS as e (e)}<option value={e}>{e}</option>{/each}
            </select>
          </label>
          <label>Retroceso
            <select bind:value={draft.terminal.backspace}>
              {#each BACKSPACE as b (b)}<option value={b}>{b}</option>{/each}
            </select>
          </label>
        </div>
        <div class="row2">
          <label>Scrollback <input type="number" min="0" bind:value={draft.terminal.scrollback} /></label>
          <label>Tema <input bind:value={draft.terminal.theme} /></label>
        </div>
        <label>Log de sesión (ruta) <input bind:value={logPath} placeholder="vacío = sin log" /></label>
        <label class="check"><input type="checkbox" bind:checked={logAppend} /> Añadir al log existente</label>
        <label class="check"><input type="checkbox" bind:checked={logInput} /> Registrar también la entrada</label>
      {:else if current === "forwards"}
        {#each fwd as f, i (i)}
          <div class="fwd">
            <select bind:value={f.kind} aria-label="Tipo de redirección">
              <option value="local">local</option>
              <option value="remote">remote</option>
              <option value="dynamic">dynamic</option>
            </select>
            <input bind:value={f.bind} aria-label="Dirección de escucha" placeholder="127.0.0.1" />
            <input type="number" bind:value={f.port} aria-label="Puerto de escucha" />
            {#if f.kind !== "dynamic"}
              <input bind:value={f.host} aria-label="Host destino" placeholder="localhost" />
              <input type="number" bind:value={f.host_port} aria-label="Puerto destino" />
            {:else}
              <span class="hint">SOCKS</span><span></span>
            {/if}
            <button type="button" class="icon-btn danger-hover" aria-label="Quitar redirección" title="Quitar" onclick={() => fwd.splice(i, 1)}><Icon name="x" /></button>
          </div>
          {@const ferr = validateForward(fromRow(f))}
          {#if ferr}<span class="fe">Redirección {i + 1}: {ferr}</span>{/if}
        {:else}
          <p class="hint">Sin redirecciones.</p>
        {/each}
        <button type="button" class="add" onclick={addForward}><Icon name="plus" />Redirección</button>
      {:else}
        <div class="f">
          <label>Dispositivo
            <select bind:value={draft.serial.device} aria-invalid={errors.device ? "true" : undefined}>
              <option value="">— elige un puerto —</option>
              {#each portOptions as p (p.name)}
                <option value={p.name}>{p.name}{p.description ? ` · ${p.description}` : ""}</option>
              {/each}
            </select>
          </label>
          {@render fe(errors.device)}
          {#if portsError}<span class="hint">No se pudieron listar los puertos ({portsError}).</span>{/if}
          {#if !portsError && ports.length === 0}<span class="hint">No se detecta ningún puerto serie conectado.</span>{/if}
        </div>
        <div class="row2">
          <div class="f">
            <label>Velocidad (baud)
              <input type="number" min="1" step="1" list="hf-bauds" bind:value={draft.serial.baud} aria-invalid={errors.baud ? "true" : undefined} />
            </label>
            <datalist id="hf-bauds">
              {#each BAUD_RATES as b (b)}<option value={b}></option>{/each}
            </datalist>
            {@render fe(errors.baud)}
          </div>
          <div class="f">
            <label>Bits de datos
              <select bind:value={draft.serial.data_bits} aria-invalid={errors.dataBits ? "true" : undefined}>
                {#each DATA_BITS as b (b)}<option value={b}>{b}</option>{/each}
              </select>
            </label>
            {@render fe(errors.dataBits)}
          </div>
        </div>
        <div class="row2">
          <label>Paridad
            <select bind:value={draft.serial.parity}>
              {#each PARITY as p (p)}<option value={p}>{p}</option>{/each}
            </select>
          </label>
          <div class="f">
            <label>Bits de parada
              <select bind:value={draft.serial.stop_bits} aria-invalid={errors.stopBits ? "true" : undefined}>
                {#each STOP_BITS as b (b)}<option value={b}>{b}</option>{/each}
              </select>
            </label>
            {@render fe(errors.stopBits)}
          </div>
        </div>
        <label>Control de flujo
          <select bind:value={draft.serial.flow}>
            {#each FLOW as f (f)}<option value={f}>{f}</option>{/each}
          </select>
        </label>
      {/if}
    </div>

    {#if error}<p class="alert err" role="alert"><Icon name="alert" />{error}</p>{/if}

    <footer>
      {#if host && ondelete}<button type="button" class="ghost del" onclick={() => ondelete?.(host)}><Icon name="trash" />Eliminar</button>{/if}
      <span class="grow"></span>
      {#if !valid}<span class="need" aria-live="polite">Faltan datos válidos</span>{/if}
      <button type="button" onclick={onclose}>Cancelar</button>
      <button class="primary" disabled={!valid || saving}>Guardar</button>
    </footer>
  </form>
</div>

<style>
  .scrim { position: fixed; inset: 0; background: var(--scrim); z-index: var(--z-drawer); animation: fade 160ms var(--ease-out); }
  .drawer {
    position: fixed; top: 0; right: 0; bottom: 0; width: min(480px, 100vw); z-index: calc(var(--z-drawer) + 1);
    display: flex; flex-direction: column; background: var(--bg-raised); border-left: 1px solid var(--border-strong); box-shadow: var(--shadow-3);
    animation: slide-in 220ms var(--ease-out);
  }
  header { display: flex; align-items: flex-start; justify-content: space-between; padding: 18px 16px 12px 20px; }
  h2 { font-size: 16px; }
  .sub { margin: 2px 0 0; color: var(--fg-dim); font-family: var(--font-mono); font-size: 12px; }
  .tabs { display: flex; gap: 4px; padding: 0 16px; border-bottom: 1px solid var(--border); overflow-x: auto; scrollbar-width: none; }
  .tabs button { height: 36px; border: 0; border-radius: 0; background: none; padding: 0 8px; color: var(--fg-dim); box-shadow: inset 0 -2px 0 transparent; white-space: nowrap; }
  .tabs button:hover:not(:disabled) { background: none; color: var(--fg); }
  .tabs button.on { color: var(--fg); box-shadow: inset 0 -2px 0 var(--accent); }
  .tabs button.bad { color: var(--danger); }
  form { flex: 1; min-height: 0; display: flex; flex-direction: column; }
  .body { flex: 1; overflow: auto; padding: 20px; display: grid; gap: 14px; align-content: start; }
  label { display: grid; gap: 5px; font-size: 12px; font-weight: 500; color: var(--fg-dim); }
  label.check { display: flex; align-items: center; gap: 9px; font-size: 13px; font-weight: 400; color: var(--fg); cursor: pointer; }
  .lbl { font-size: 12px; font-weight: 500; color: var(--fg-dim); }
  .f { display: grid; gap: 5px; align-content: start; min-width: 0; }
  .fe { font-size: 12px; color: var(--danger); line-height: 1.35; }
  .need { font-size: 12px; color: var(--fg-dim); }
  .opts { display: grid; gap: 10px; margin: 4px 0 0; padding: 14px; border: 1px solid var(--border); border-radius: var(--r); }
  legend { padding: 0 6px; margin-left: -6px; font-size: 12px; font-weight: 500; color: var(--fg-dim); }
  .row2 { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
  .row2 > * { min-width: 0; }
  .host-row { grid-template-columns: 1fr 120px; }
  .fwd { display: grid; grid-template-columns: 92px 1fr 72px 1fr 72px auto; gap: 6px; align-items: center; }
  .id-row { display: grid; grid-template-columns: 1fr auto; gap: 6px; align-items: center; }
  .actions-row { display: flex; flex-wrap: wrap; gap: 8px; }
  .add { justify-self: start; }
  .hint { font-size: 12px; color: var(--fg-dim); margin: 0; }
  .alert.err { margin: 0 20px 12px; }
  footer { display: flex; align-items: center; flex-wrap: wrap; gap: 8px; padding: 12px 16px 12px 20px; border-top: 1px solid var(--border); background: var(--bg-elev); }
  .del:hover:not(:disabled) { color: var(--danger); background: var(--danger-soft); }
  .grow { flex: 1; }
  @media (max-width: 520px) {
    .row2, .host-row, .fwd { grid-template-columns: 1fr; }
  }
  @keyframes fade { from { opacity: 0; } }
  @keyframes slide-in { from { transform: translateX(24px); opacity: 0; } }
</style>
