<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { hostPasswordSet, hostSave, otpList, pickIdentityFile, pickRdpFolder, serialPorts } from "../lib/api";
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
  import LanSearch from "./LanSearch.svelte";
  import { fillFrom } from "../lib/lan";
  import { isAndroid } from "../lib/shortcuts";
  import { t } from "../lib/i18n.svelte";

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
  const SECTIONS: [Section, string][] = $derived([
    ["general", t("cmpHostForm.secGeneral")],
    ["auth", t("cmpHostForm.secAuth")],
    ["terminal", t("cmpHostForm.secTerminal")],
    ["forwards", t("cmpHostForm.secForwards")],
    ["serial", t("cmpHostForm.secSerial")],
  ]);
  // Sin tn3270: el backend no lo admite en el escritorio.
  const PROTOCOLS: Protocol[] = ["ssh", "telnet", "telnet-tls", "raw", "serial", "local-shell", "rdp", "ftp"];
  // Android no incluye RDP (el backend lo rechaza): solo se muestra si el host ya lo era.
  const RDP_QUALITIES: [RdpQuality, string][] = $derived([
    ["auto", t("cmpHostForm.qAuto")],
    ["high", t("cmpHostForm.qHigh")],
    ["medium", t("cmpHostForm.qMedium")],
    ["low", t("cmpHostForm.qLow")],
  ]);
  const PROTOCOL_LABELS: Record<string, string> = $derived({
    ssh: "SSH",
    telnet: "Telnet",
    "telnet-tls": "Telnet TLS",
    raw: "RAW",
    serial: t("cmpHostForm.protoSerial"),
    "local-shell": t("cmpHostForm.protoLocal"),
    rdp: "RDP (Windows)",
    ftp: "FTP / FTPS",
  });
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
  let lan = $state(false);
  let password = $state("");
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
    return [{ id: otpEntry, label: t("cmpHostForm.otpMissing", { id: otpEntry }), algorithm: "sha1", digits: 6, kind: { type: "totp", period: 30 } }, ...otpEntries];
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
  const isFtp = $derived(draft.protocol === "ftp");
  const isTelnetTls = $derived(draft.protocol === "telnet-tls");
  // Bastiones posibles para RDP: las sesiones SSH guardadas.
  const sshHosts = $derived(app.hosts.filter((h) => h.protocol === "ssh"));
  const isNet = $derived(!isSerial && !isLocal);
  // Cambiar de protocolo (o de cifrado en FTP) lleva el puerto por defecto solo si no se había tocado.
  function onProtocol() {
    if (![22, 3389, 21, 990].includes(draft.port)) return;
    draft.port = isRdp ? 3389 : !isFtp ? 22 : draft.ftp_security === "implicit" ? 990 : 21;
  }

  // Pestañas según el protocolo; si la activa desaparece (cambió el protocolo), vuelve a General.
  const sections = $derived(
    SECTIONS.filter(([id]) => (id === "auth" || id === "forwards" ? isSsh : id === "serial" ? isSerial : id === "terminal" ? !isRdp && !isFtp : true)),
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
      user: isSsh || isRdp || isFtp ? d.user?.trim() || null : null,
      folder: normFolder(d.folder),
      local_command: isLocal ? d.local_command?.trim() || null : null,
      identity_files: isSsh ? parseIdentityText(ids.join("\n")) : [],
      forwards: isSsh ? fwd.map(fromRow) : [],
      log: logPath.trim() ? { path: logPath.trim(), append: logAppend, log_input: logInput } : null,
      button_bar: d.button_bar || null,
      mac: isNet ? d.mac?.trim() || null : null,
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
    general: !!(errors.name || errors.host || errors.port || errors.mac || errors.crl),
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
    return [{ name: cur, description: t("cmpHostForm.notDetected") }, ...ports];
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

  async function forgetPassword() {
    if (!originalName) return;
    try {
      await hostPasswordSet(originalName, null);
      password = "";
      toast(t("cmpHostForm.passwordForgotten"), "info");
    } catch (e) {
      toast(errMsg(e));
    }
  }

  async function pickShared() {
    try {
      const p = await pickRdpFolder();
      if (p) draft.rdp_drive = p;
    } catch (e) {
      toast(errMsg(e));
    }
  }

  // Sin carpeta no queda el permiso de escritura para la siguiente que se elija.
  function setShared(path: string) {
    draft.rdp_drive = path || null;
    if (!path) draft.rdp_drive_write = false;
  }

  async function save(e: SubmitEvent) {
    e.preventDefault();
    if (!valid || saving) return;
    saving = true;
    error = "";
    try {
      await hostSave(candidate, originalName);
      // El host ya está guardado: si falla el llavero se avisa, pero no se repite el alta.
      const failed = password && (isSsh || isRdp || (isFtp && candidate.user)) ? await hostPasswordSet(candidate.name, password).then(() => "", errMsg) : "";
      if (failed) toast(t("cmpHostForm.passwordFailed", { error: failed }));
      else toast(t("cmpHostForm.saved"), "info");
      onsaved();
    } catch (err) {
      error = errMsg(err);
    } finally {
      saving = false;
    }
  }
</script>

<svelte:window onkeydown={(e) => e.key === "Escape" && (lan ? (lan = false) : onclose())} />

{#snippet fe(msg: string | undefined)}
  {#if msg}<span class="fe">{msg}</span>{/if}
{/snippet}

{#snippet passwordField()}
  <label>{t("cmpHostForm.password")} <input type="password" bind:value={password} autocomplete="new-password" placeholder={originalName ? t("cmpHostForm.passwordKeepPh") : t("cmpHostForm.passwordPh")} /></label>
  <p class="hint">{t("cmpHostForm.passwordHint")}</p>
  {#if originalName}
    <div class="actions-row"><button type="button" class="add" onclick={forgetPassword}><Icon name="trash" />{t("cmpHostForm.forgetPassword")}</button></div>
  {/if}
{/snippet}

<div class="scrim" onclick={onclose} role="presentation"></div>
<div class="drawer" role="dialog" aria-modal="true" aria-labelledby="hf-title">
  <header>
    <div>
      <h2 id="hf-title">{host ? t("cmpHostForm.editHost") : t("cmpHostForm.newHost")}</h2>
      {#if host}<p class="sub">{host.name}</p>{/if}
    </div>
    <button class="icon-btn" aria-label={t("cmpHostForm.close")} title={t("cmpHostForm.closeEsc")} onclick={onclose}><Icon name="x" /></button>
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
            <label>{t("cmpHostForm.name")} <input bind:value={draft.name} required autocomplete="off" aria-invalid={errors.name ? "true" : undefined} /></label>
            {@render fe(errors.name)}
          </div>
          <div class="f">
            <label>{t("cmpHostForm.protocol")}
              <select bind:value={draft.protocol} onchange={onProtocol}>
                {#each PROTOCOLS.filter((p) => (p !== "serial" && p !== "rdp") || !android || draft.protocol === p) as p (p)}<option value={p}>{PROTOCOL_LABELS[p]}</option>{/each}
              </select>
            </label>
          </div>
        </div>

        {#if isNet}
          <div class="row2 host-row">
            <div class="f">
              <label>{t("cmpHostForm.host")} <input bind:value={draft.host} required autocomplete="off" aria-invalid={errors.host ? "true" : undefined} /></label>
              {@render fe(errors.host)}
            </div>
            <div class="f">
              <label>{t("cmpHostForm.port")} <input type="number" min="1" max="65535" bind:value={draft.port} aria-invalid={errors.port ? "true" : undefined} /></label>
              {@render fe(errors.port)}
            </div>
          </div>
          {#if !android}
            <div class="actions-row"><button type="button" class="add" onclick={() => (lan = true)}><Icon name="search" />{t("lan.title")}</button></div>
          {/if}
        {/if}

        {#if isNet}
          <div class="f">
            <label>{t("cmpHostForm.mac")} <input bind:value={draft.mac} placeholder="00:11:22:33:44:55" autocomplete="off" spellcheck="false" aria-invalid={errors.mac ? "true" : undefined} /></label>
            {@render fe(errors.mac)}
          </div>
        {/if}

        {#if isRdp}
          <label>{t("cmpHostForm.user")} <input bind:value={draft.user} autocomplete="off" placeholder={t("cmpHostForm.userRdpPh")} /></label>
          {@render passwordField()}
          <label>{t("cmpHostForm.performance")}
            <select bind:value={draft.rdp_quality}>
              {#each RDP_QUALITIES as [q, label] (q)}<option value={q}>{label}</option>{/each}
            </select>
          </label>
          <label class="check"><input type="checkbox" bind:checked={draft.rdp_clipboard} /> {t("cmpHostForm.shareClipboard")}</label>
          <label class="check"><input type="checkbox" bind:checked={() => draft.rdp_audio ?? false, (v) => (draft.rdp_audio = v)} /> {t("cmpHostForm.playAudio")}</label>
          <label>{t("cmpHostForm.sharedFolder")}
            <input bind:value={() => draft.rdp_drive ?? "", setShared} placeholder={t("cmpHostForm.sharedFolderPh")} autocomplete="off" />
          </label>
          <button type="button" class="add" onclick={pickShared}><Icon name="folder" />{t("cmpHostForm.pickSharedFolder")}</button>
          {#if draft.rdp_drive}
            <label class="check"><input type="checkbox" bind:checked={() => draft.rdp_drive_write ?? false, (v) => (draft.rdp_drive_write = v)} /> {t("cmpHostForm.sharedWrite")}</label>
            <p class="hint">{t("cmpHostForm.sharedHint")}</p>
          {/if}
          <label>{t("cmpHostForm.via")}
            <select bind:value={draft.rdp_via}>
              <option value={null}>{t("cmpHostForm.direct")}</option>
              {#if draft.rdp_via && !sshHosts.some((h) => h.name === draft.rdp_via)}
                <option value={draft.rdp_via}>{draft.rdp_via} {t("cmpHostForm.notFound")}</option>
              {/if}
              {#each sshHosts as h (h.name)}<option value={h.name}>{h.name}</option>{/each}
            </select>
          </label>
          <p class="hint">{t("cmpHostForm.rdpHint")}</p>
        {/if}

        {#if isFtp}
          <label>{t("cmpHostForm.user")} <input bind:value={draft.user} autocomplete="off" placeholder={t("cmpHostForm.userFtpPh")} /></label>
          {#if draft.user?.trim()}{@render passwordField()}{/if}
          <label>{t("cmpHostForm.ftpSecurity")}
            <select bind:value={() => draft.ftp_security ?? "tls", (v) => (draft.ftp_security = v)} onchange={onProtocol}>
              <option value="tls">{t("cmpHostForm.ftpTls")}</option>
              <option value="implicit">{t("cmpHostForm.ftpImplicit")}</option>
              <option value="plain">{t("cmpHostForm.ftpPlain")}</option>
            </select>
          </label>
          <p class="hint" role="status">{t(draft.ftp_security === "plain" ? "cmpHostForm.ftpPlainWarn" : "cmpHostForm.ftpTlsHint")}</p>
          <label class="check"><input type="checkbox" bind:checked={() => draft.ftp_active ?? false, (v) => (draft.ftp_active = v)} /> {t("cmpHostForm.ftpActive")}</label>
          <p class="hint">{t("cmpHostForm.ftpActiveHint")}</p>
          <label>{t("cmpHostForm.ftpCharset")}
            <select bind:value={draft.encoding}>
              {#each CHARSETS.filter(([v]) => v !== "cp437") as [v, l] (v)}<option value={v}>{l}</option>{/each}
            </select>
          </label>
          <p class="hint">{t("cmpHostForm.ftpCharsetHint")}</p>
        {/if}

        {#if isLocal}
          <label>{t("cmpHostForm.localCmd")} <input bind:value={draft.local_command} placeholder={t("cmpHostForm.localCmdPh")} /></label>
        {/if}

        {#if app.buttonBars.length > 0 || draft.button_bar}
          <label>{t("cmpHostForm.buttonBar")}
            <select bind:value={draft.button_bar}>
              <option value={null}>{t("cmpHostForm.lastUsed")}</option>
              {#if draft.button_bar && !app.buttonBars.some((b) => b.name === draft.button_bar)}
                <option value={draft.button_bar}>{draft.button_bar} {t("cmpHostForm.notFound")}</option>
              {/if}
              {#each app.buttonBars as b (b.name)}<option value={b.name}>{b.name}</option>{/each}
            </select>
          </label>
        {/if}

        {#if isTelnetTls}
          <label>{t("cmpHostForm.revocation")}
            <select bind:value={revMode} aria-describedby="crl-help" aria-invalid={errors.crl ? "true" : undefined}>
              <option value="off">{t("cmpHostForm.revOff")}</option>
              <option value="soft">{t("cmpHostForm.revSoft")}</option>
              <option value="strict">{t("cmpHostForm.revStrict")}</option>
            </select>
          </label>
          <label>{t("cmpHostForm.crlFiles")}
            <textarea rows="3" bind:value={crlText} placeholder={t("cmpHostForm.crlPh")} autocomplete="off" aria-describedby="crl-help"></textarea>
          </label>
          <p id="crl-help" class="hint">{t("cmpHostForm.crlHelp")}</p>
          {@render fe(errors.crl)}
        {/if}

        <label>{t("cmpHostForm.folder")}
          <input list="hf-folders" bind:value={draft.folder} placeholder={t("cmpHostForm.folderPh")} autocomplete="off" />
        </label>
        <datalist id="hf-folders">
          {#each folders as f (f)}<option value={f}></option>{/each}
        </datalist>

        <label>{t("cmpHostForm.template")}
          <select bind:value={draft.template}>
            <option value="">{t("cmpHostForm.none")}</option>
            {#each sesiones.filter((h) => h.name !== originalName) as h (h.name)}<option value={h.name}>{h.name}{h.is_template ? " " + t("cmpHostForm.templateTag") : ""}</option>{/each}
          </select>
        </label>
        <label class="check"><input type="checkbox" bind:checked={draft.is_template} /> {t("cmpHostForm.isTemplate")}</label>

        {#if isSsh}
          <label>ProxyJump <input bind:value={draft.proxy_jump} placeholder={t("cmpHostForm.proxyJumpPh")} autocomplete="off" /></label>
          <label>{t("cmpHostForm.proxy")} <input bind:value={draft.proxy} placeholder={t("cmpHostForm.proxyPh")} autocomplete="off" /></label>
          <div class="row2">
            <div class="f">
              <label>{t("cmpHostForm.timeout")} <input type="number" min="1" bind:value={draft.connect_timeout_secs} aria-invalid={errors.timeout ? "true" : undefined} /></label>
              {@render fe(errors.timeout)}
            </div>
            <div class="f">
              <label>{t("cmpHostForm.keepalive")} <input type="number" min="0" bind:value={draft.keepalive_secs} aria-invalid={errors.keepalive ? "true" : undefined} /></label>
              {@render fe(errors.keepalive)}
            </div>
          </div>
          <div class="row2">
            <div class="f">
              <label>{t("cmpHostForm.keepaliveMax")} <input type="number" min="1" bind:value={draft.keepalive_max} aria-invalid={errors.keepaliveMax ? "true" : undefined} /></label>
              {@render fe(errors.keepaliveMax)}
            </div>
            <div class="f">
              <label>{t("cmpHostForm.reconnect")} <input type="number" min="0" bind:value={draft.reconnect_attempts} aria-invalid={errors.reconnect ? "true" : undefined} /></label>
              {@render fe(errors.reconnect)}
            </div>
          </div>
        {/if}
      {:else if current === "auth"}
        <label>{t("cmpHostForm.user")} <input bind:value={draft.user} autocomplete="off" placeholder={t("cmpHostForm.userAuthPh")} /></label>
        {@render passwordField()}

        <div class="f" role="group" aria-label={t("cmpHostForm.idFiles")}>
          <span class="lbl">{t("cmpHostForm.idFiles")}</span>
          {#each ids as _, i (i)}
            <div class="id-row">
              <input bind:value={ids[i]} aria-label={t("cmpHostForm.idFileN", { n: i + 1 })} placeholder="~/.ssh/id_ed25519" autocomplete="off" />
              <button type="button" class="icon-btn danger-hover" aria-label={t("cmpHostForm.removeFileN", { n: i + 1 })} title={t("cmpHostForm.remove")} onclick={() => ids.splice(i, 1)}><Icon name="x" /></button>
            </div>
          {:else}
            <p class="hint">{t("cmpHostForm.noIds")}</p>
          {/each}
          <div class="actions-row">
            <button type="button" class="add" onclick={pickKey}><Icon name="folder" />{t("cmpHostForm.pickFile")}</button>
            <button type="button" class="add" onclick={() => ids.push("")}><Icon name="plus" />{t("cmpHostForm.typePath")}</button>
          </div>
        </div>

        <div class="row2">
          <label>{t("cmpHostForm.authAttempts")} <input type="number" min="1" bind:value={draft.max_auth_attempts} aria-invalid={errors.maxAuth ? "true" : undefined} /></label>
          <label>PKCS#11 provider <input bind:value={draft.pkcs11_provider} autocomplete="off" /></label>
        </div>
        {@render fe(errors.maxAuth)}
        <label>OTP (MFA)
          <select bind:value={otpEntry} aria-describedby={otpEntry ? "otp-help" : undefined}>
            <option value="">{t("cmpHostForm.noneM")}</option>
            {#each otpOptions as o (o.id)}
              <option value={o.id}>{o.issuer ? `${o.issuer} · ` : ""}{o.label}</option>
            {/each}
          </select>
        </label>
        {#if otpEntry}
          <label>{t("cmpHostForm.promptText")}
            <input bind:value={otpPrompt} placeholder="code" autocomplete="off" aria-describedby="otp-help" />
          </label>
          <p id="otp-help" class="hint">{t("cmpHostForm.otpHelp")}</p>
        {/if}
        <fieldset class="opts">
          <legend>{t("cmpHostForm.sshOptions")}</legend>
          <label class="check"><input type="checkbox" bind:checked={draft.forward_agent} /> {t("cmpHostForm.forwardAgent")}</label>
          {#if !android}
            <label class="check" title={t("cmpHostForm.x11Title")}><input type="checkbox" bind:checked={draft.forward_x11} /> {t("cmpHostForm.forwardX11")}</label>
            {#if draft.forward_x11}
              <label class="check" title={t("cmpHostForm.x11UntrustedTitle")}><input type="checkbox" bind:checked={draft.x11_untrusted} /> {t("cmpHostForm.x11Untrusted")}</label>
            {/if}
          {/if}
          <label class="check"><input type="checkbox" bind:checked={draft.require_strict_kex} /> {t("cmpHostForm.strictKex")}</label>
          <label class="check"><input type="checkbox" bind:checked={draft.gssapi} /> GSSAPI</label>
          <label class="check"><input type="checkbox" bind:checked={draft.gssapi_delegate} /> {t("cmpHostForm.gssapiDelegate")}</label>
          <label class="check"><input type="checkbox" bind:checked={draft.legacy_algorithms} /> {t("cmpHostForm.legacy")}</label>
        </fieldset>
        <p class="hint">{t("cmpHostForm.pwdNever")}</p>
      {:else if current === "terminal"}
        <label>TERM <input bind:value={draft.term} /></label>
        <label>{t("cmpHostForm.charset")}
          <select bind:value={draft.encoding}>
            {#each CHARSETS as [v, l] (v)}<option value={v}>{l}</option>{/each}
          </select>
        </label>
        <div class="row2">
          <label>{t("cmpHostForm.emulation")}
            <select bind:value={draft.terminal.emulation}>
              {#each EMULATIONS as e (e)}<option value={e}>{e}</option>{/each}
            </select>
          </label>
          <label>{t("cmpHostForm.backspace")}
            <select bind:value={draft.terminal.backspace}>
              {#each BACKSPACE as b (b)}<option value={b}>{b}</option>{/each}
            </select>
          </label>
        </div>
        <div class="row2">
          <label>Scrollback <input type="number" min="0" bind:value={draft.terminal.scrollback} /></label>
          <label>{t("cmpHostForm.theme")} <input bind:value={draft.terminal.theme} /></label>
        </div>
        <label>{t("cmpHostForm.logPath")} <input bind:value={logPath} placeholder={t("cmpHostForm.logPh")} /></label>
        <label class="check"><input type="checkbox" bind:checked={logAppend} /> {t("cmpHostForm.logAppend")}</label>
        <label class="check"><input type="checkbox" bind:checked={logInput} /> {t("cmpHostForm.logInput")}</label>
      {:else if current === "forwards"}
        {#each fwd as f, i (i)}
          <div class="fwd">
            <select bind:value={f.kind} aria-label={t("cmpHostForm.fwdKind")}>
              <option value="local">{t("forwards.kindLocal")}</option>
              <option value="remote">{t("forwards.kindRemote")}</option>
              <option value="dynamic">{t("forwards.kindDynamic")}</option>
            </select>
            <input bind:value={f.bind} aria-label={t("cmpHostForm.fwdBind")} placeholder="127.0.0.1" />
            <input type="number" bind:value={f.port} aria-label={t("cmpHostForm.fwdPort")} />
            {#if f.kind !== "dynamic"}
              <input bind:value={f.host} aria-label={t("cmpHostForm.fwdHost")} placeholder="localhost" />
              <input type="number" bind:value={f.host_port} aria-label={t("cmpHostForm.fwdHostPort")} />
            {:else}
              <span class="hint">SOCKS</span><span></span>
            {/if}
            <button type="button" class="icon-btn danger-hover" aria-label={t("cmpHostForm.removeFwd")} title={t("cmpHostForm.remove")} onclick={() => fwd.splice(i, 1)}><Icon name="x" /></button>
          </div>
          {@const ferr = validateForward(fromRow(f))}
          {#if ferr}<span class="fe">{t("cmpHostForm.fwdError", { n: i + 1, err: ferr })}</span>{/if}
        {:else}
          <p class="hint">{t("cmpHostForm.noFwds")}</p>
        {/each}
        <button type="button" class="add" onclick={addForward}><Icon name="plus" />{t("cmpHostForm.fwd")}</button>
      {:else}
        <div class="f">
          <label>{t("cmpHostForm.device")}
            <select bind:value={draft.serial.device} aria-invalid={errors.device ? "true" : undefined}>
              <option value="">{t("cmpHostForm.pickPort")}</option>
              {#each portOptions as p (p.name)}
                <option value={p.name}>{p.name}{p.description ? ` · ${p.description}` : ""}</option>
              {/each}
            </select>
          </label>
          {@render fe(errors.device)}
          {#if portsError}<span class="hint">{t("cmpHostForm.portsFail", { e: portsError })}</span>{/if}
          {#if !portsError && ports.length === 0}<span class="hint">{t("cmpHostForm.noPorts")}</span>{/if}
        </div>
        <div class="row2">
          <div class="f">
            <label>{t("cmpHostForm.baud")}
              <input type="number" min="1" step="1" list="hf-bauds" bind:value={draft.serial.baud} aria-invalid={errors.baud ? "true" : undefined} />
            </label>
            <datalist id="hf-bauds">
              {#each BAUD_RATES as b (b)}<option value={b}></option>{/each}
            </datalist>
            {@render fe(errors.baud)}
          </div>
          <div class="f">
            <label>{t("cmpHostForm.dataBits")}
              <select bind:value={draft.serial.data_bits} aria-invalid={errors.dataBits ? "true" : undefined}>
                {#each DATA_BITS as b (b)}<option value={b}>{b}</option>{/each}
              </select>
            </label>
            {@render fe(errors.dataBits)}
          </div>
        </div>
        <div class="row2">
          <label>{t("cmpHostForm.parity")}
            <select bind:value={draft.serial.parity}>
              {#each PARITY as p (p)}<option value={p}>{p}</option>{/each}
            </select>
          </label>
          <div class="f">
            <label>{t("cmpHostForm.stopBits")}
              <select bind:value={draft.serial.stop_bits} aria-invalid={errors.stopBits ? "true" : undefined}>
                {#each STOP_BITS as b (b)}<option value={b}>{b}</option>{/each}
              </select>
            </label>
            {@render fe(errors.stopBits)}
          </div>
        </div>
        <label>{t("cmpHostForm.flow")}
          <select bind:value={draft.serial.flow}>
            {#each FLOW as f (f)}<option value={f}>{f}</option>{/each}
          </select>
        </label>
      {/if}
    </div>

    {#if error}<p class="alert err" role="alert"><Icon name="alert" />{error}</p>{/if}

    <footer>
      {#if host && ondelete}<button type="button" class="ghost del" onclick={() => ondelete?.(host)}><Icon name="trash" />{t("cmpHostForm.delete")}</button>{/if}
      <span class="grow"></span>
      {#if !valid}<span class="need" aria-live="polite">{t("cmpHostForm.invalid")}</span>{/if}
      <button type="button" onclick={onclose}>{t("common.cancel")}</button>
      <button class="primary" disabled={!valid || saving}>{t("cmpHostForm.save")}</button>
    </footer>
  </form>
</div>

{#if lan}
  <LanSearch
    onclose={() => (lan = false)}
    onpick={(f, mac) => {
      Object.assign(draft, fillFrom(f, mac, draft));
      lan = false;
    }}
  />
{/if}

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
