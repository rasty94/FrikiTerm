# FrikiTerm Desktop (Tauri v2): plan y contrato

Interfaz gráfica tipo Termius/SecureCRT sobre el núcleo Rust. La terminal se pinta con xterm.js; los secretos nunca entran en el webview.

## Stack

Svelte 5 (runes) + Vite + TypeScript, sin kit de UI. `@xterm/xterm`, `@xterm/addon-fit`, `@xterm/addon-webgl` (si se pierde el contexto WebGL, se descarta y se usa el renderizado DOM), `@tauri-apps/api`.

## Estructura

```
apps/desktop/
  package.json  vite.config.ts  svelte.config.js  tsconfig.json  index.html
  src/  App.svelte  lib/{api.ts,types.ts,state.svelte.ts,theme.css}  views/*  components/*
  src-tauri/
    Cargo.toml        # paquete friki-desktop con su PROPIO [workspace] y Cargo.lock
    build.rs          # tauri_build + AppManifest::commands(&[...]) (lista blanca)
    tauri.conf.json  capabilities/main.json  deny.toml  icons/
    src/ main.rs state.rs error.rs dto.rs cmd/{hosts,term,sftp,keys,fwd}.rs
```

- El `Cargo.toml` raíz lleva `exclude = ["apps/desktop/src-tauri"]`: el CI actual (`--workspace`, MSRV) no necesita webkit2gtk. Los `friki-*` son dependencias por ruta (`../../../crates/...`).
- `src-tauri/deny.toml` copia la política raíz y añade las excepciones que pida `cargo deny check`, cada una con motivo y fecha de revisión.

## Contrato Rust ↔ UI

Error de todos los comandos: `Result<T, CmdError>` con `CmdError { kind, message }`, `kind ∈ "auth" | "hostkey" | "network" | "notfound" | "denied" | "invalid" | "unsupported" | "other"` (desde `friki_ssh::Error` y `friki_xfer::ErrorKind`). Identificadores `u64`: `TermId`, `ConnId`, `SftpId`, `PromptId`, `JobId`.

### Eventos globales

`app_subscribe(events: Channel<AppEvent>)` al arrancar (con Channel no hace falta permiso de eventos).

```rust
enum AppEvent {
  Prompt { id: PromptId, prompt: Prompt },
  Transfer { sftp: SftpId, ev: TransferEvent },   // refleja QueueEvent
  Forward { conn: ConnId, status: ForwardStatus },
  ConnClosed { conn: ConnId, reason: Option<String> },
}
enum Prompt {
  HostKeyUnknown { host, port, algorithm, fingerprint },
  HostKeyChanged { host, port, algorithm, fingerprint, previous_fingerprint },
  Password { user, host }, Passphrase { key_path },
  KbdInteractive { host, name, instructions, prompts: Vec<{ text, echo }> },
}
```

`prompt_answer(id, answer: PromptAnswer)`, con `PromptAnswer = HostKey { decision: Reject | AcceptOnce | AcceptAndSave } | Secret { value: Option<Zeroizing<String>>, remember: bool } | Multi { values: Option<Vec<Zeroizing<String>>> }`.

- Rust guarda `PromptId → (tipo esperado, oneshot)`. Los id son aleatorios y de un solo uso, y una respuesta de otro tipo da `invalid`.
- 120 s sin respuesta, o cerrar la ventana, cuenta como rechazo.
- `remember` guarda el secreto con `friki_core::secrets` (`password:{user}@{host}:{port}`). Antes de preguntar se mira el llavero.
- Rust nunca envía un secreto al webview.

### Hosts

- `hosts_list() -> Vec<SessionConfig>`
- `host_save(host, previous_name: Option<String>)`: valida el nombre con `safe_name`, el puerto, la carpeta, y rechaza `protocol != Tn3270`. Al renombrar, borra el fichero anterior.
- `host_delete(name)`
- `hosts_import_ssh_config() -> { added, warnings }`
- `hosts_import(source: "putty" | "securecrt" | "rdp" | "mremoteng" | "remmina", path?: string) -> { added, warnings }`: sin `path` abre el diálogo nativo (carpeta para SecureCRT y Remmina, fichero para PuTTY, fichero `.rdp` filtrado por extensión para `rdp`, `.xml` para mRemoteNG; con `path` Remmina acepta un único `.remmina`). Sin importar en Android (`not_on_android`). Comparte con `hosts_import_ssh_config` el guardado sin pisar (`friki_core::config::guardar_importadas`).

### Terminal

- `term_open(target: Saved{name} | Quick{spec} | Local, cols, rows, output: Channel<bytes>, events: Channel<TermEvent>) -> TermId`. Vuelve al momento y conecta en segundo plano.
  - La salida va en bytes crudos (ArrayBuffer), agrupados en trozos de unos 64 KB cada ~16 ms.
  - `TermEvent = Opened { conn: Option<ConnId>, warnings, negotiated, forwards } | Failed { error } | Exit { code } | Closed | Lost { reason }`.
- `term_write(id, data: Vec<u8>)`, `term_resize(id, cols, rows)`, `term_close(id)`.

### Conexiones (solo SSH)

- `conn_open(host) -> ConnId`, `conn_close(conn)`.
- El SSH de una terminal se registra como `ConnId` (`Arc<Connection>`), así SFTP y redirecciones la reutilizan. La conexión se cierra cuando se va su último usuario.

### SFTP, FTP y transferencias

Un host FTP también tiene `ConnId`, pero sin `Connection`: su sesión de ficheros se abre al conectar (`cmd/ftp.rs`) y `sftp_open` devuelve esa misma.

- `sftp_open(conn) -> SftpId`
- `local_root() -> String` (home)
- `local_pick_root() -> Option<String>`: el diálogo lo abre Rust con `tauri-plugin-dialog`; el webview no tiene permiso de diálogos.
- `fs_list(fs: Local{root} | Remote{sftp}, path) -> Vec<EntryDto>`, `fs_mkdir`, `fs_rename(fs, from, to)`, `fs_remove(fs, path, recursive)`. Lo local pasa siempre por `LocalFs::new(root)`.
- `xfer_enqueue(sftp, local_root, jobs: Vec<{direction, src, dst, recursive}>) -> Vec<JobId>`: una `friki_xfer::Queue` por (sftp, raíz), con `Resume::Auto`.
- `xfer_upload_paths(sftp, paths, remote_dir) -> Vec<JobId>`: para ficheros soltados desde el sistema. Cada ruta debe ser absoluta y existir, y se encola con `LocalFs` en su directorio padre.
- `xfer_cancel(sftp, job)`, `xfer_pause(sftp, paused)`

### RDP (Windows, prototipo)

Protocolo `rdp` en hosts guardados y en conexión rápida (ver abajo). Crate `crates/friki-rdp`, feature `rdp` (por defecto en escritorio; en Android devuelve `unsupported`). No se ha probado contra un Windows real: solo contra un servidor falso (`ironrdp-server`) en las pruebas.

- Comandos: `rdp_open(host, quick, width, height, frames, events) -> RdpId` (`quick` = `{host, port, user}` opcional; si va, `host` se ignora), `rdp_input(id, input)`, `rdp_close(id)`. El backend posee la conexión y envía por el `Channel` solo los rectángulos cambiados: `u16 n` y, por rectángulo, `u16 x,y,w,h` + RGBA (little-endian). La UI los pinta en un `<canvas>` con `putImageData`; teclado (`KeyboardEvent.code` a scancode) y ratón vuelven por `rdp_input`.
- Conexión rápida RDP: en el campo «+» → conexión rápida se escribe `rdp://usuario@host:puerto` (puerto 3389 por defecto; usuario `DOMINIO\\usuario` válido). Se eligió el prefijo y no un selector porque el campo, su historial (chips) y la restauración del espacio de trabajo ya son una cadena `usuario@host:puerto`, así que no hace falta estado de UI nuevo. Mismas garantías que un host guardado (NLA, huella en `known_rdp_hosts`, calidad `auto`, portapapeles activo). La contraseña se pide en el diálogo y solo se guarda en el llavero si se marca la casilla, igual que en SSH. No se recuerda el perfil `auto` (no hay host al que escribirlo) y no hay «guardar como host» (SSH tampoco lo tiene). En Android el prefijo `rdp://` se rechaza con un aviso. Si «restaurar conexiones rápidas» está activo, la pestaña RDP se restaura (con `rdp: true` en el destino guardado, sin contraseña). `restoreWorkspace` ahora carga la lista de hosts antes de montar las pestañas: antes, un host RDP guardado restaurado al arrancar montaba un `TerminalPane` (SSH) porque `app.hosts` aún estaba vacío.
- Seguridad: solo NLA (CredSSP/NTLM); nunca seguridad RDP heredada. El certificado TLS se fija por huella, como `known_hosts`: se pregunta la primera vez y se guarda en `known_rdp_hosts`; si cambia, se avisa y no se conecta en silencio (el certificado nuevo se añade, el antiguo no se retira). La contraseña va al llavero, nunca al TOML.
- Calidad (`rdp_quality`: `auto`, `low`, `medium`, `high`). Perfiles: alta 32 bpp, RemoteFX, 60 fps; media 16 bpp, RemoteFX, sin fondo ni animaciones, 30 fps; baja 16 bpp, sin RemoteFX, sin temas, 15 fps y fusión agresiva de rectángulos. Color y efectos se negocian al conectar (cambiarlos exige reconectar); fps y fusión se aplican en caliente.
- Modo `auto`: cada segundo mide RTT (aproximado: pulsación a siguiente cambio de pantalla), bytes/s y retraso de pintado. Estrés: RTT > 120 ms, > 2,5 MB/s, más de 3 fotogramas sin pintar o carga de pintado > 0,5. Calma: RTT < 60 ms, < 1 MB/s, retraso <= 1 y carga < 0,25. Baja un nivel tras 3 muestras seguidas de estrés y sube uno tras 10 de calma; la zona intermedia reinicia los contadores. El perfil inicial sale de la última medida recordada (`rdp_last_profile`) o del RTT de conexión (< 40 ms alta, < 120 media, resto baja).
- Tamaño de la ventana (canal dinámico Display Control, MS-RDPEDISP): al redimensionar la vista, tras 400 ms sin cambios, `rdp_input` con `resize` pide al servidor el tamaño de la zona útil. Se pide en píxeles lógicos (CSS), sin multiplicar por `devicePixelRatio`: un escritorio de tamaño físico en una pantalla 2x pesaría 4 veces más y Windows lo vería a escala 100 %; a cambio, en pantallas de alta densidad el texto se ve algo suave. Límites del protocolo: cada dimensión entre 200 y 8192, ancho par y, si el servidor lo anuncia, área máxima por monitor (se reduce conservando la proporción). Cuando el servidor reactiva la pantalla (lo pida el cliente o no), se renegocia sin cortar la sesión y el lienzo pasa al tamaño nuevo; el cambio viaja por el mismo canal binario que los rectángulos para que no se desordene con ellos (`u16 0xFFFF, w, h`). Si el servidor no anuncia Display Control, no se pide nada: el lienzo se escala por CSS y la barra de estado muestra «escalado». Un tamaño de escritorio anunciado por el servidor fuera de 200..8192 por dimensión o por encima de 8K UHD se rechaza con error de protocolo antes de reservar la imagen.
- Portapapeles (`rdp_clipboard`, activado por defecto; casilla en el formulario del host): solo texto (`CF_UNICODETEXT`, MS-RDPECLIP), sin ficheros ni imágenes. Es un canal por el que pueden salir datos: desactivado, el canal `cliprdr` ni se anuncia al servidor. Lo copiado en Windows se pide al instante y se escribe en el portapapeles local con la API web (`navigator.clipboard.writeText`, como la copia del terminal). Lo local se lee (`readText`) cuando el lienzo o la ventana recuperan el foco y solo en la sesión que se está viendo; no se reenvía lo que ya se sincronizó. Cota de 1 MiB de texto (UTF-8) en cada sentido: lo que pase se descarta (hacia el servidor, con aviso; desde el servidor, sin él). El contenido no se registra en ningún log.
- Sonido (`rdp_audio`, desactivado; canal `rdpsnd`, `ironrdp-rdpsnd-native` sobre cpal): solo salida, en PCM (sin Opus ni AAC, para no compilar códecs en C). No hay micrófono. Probada la negociación contra `ironrdp-server`; que suene no se ha comprobado.
- Carpeta compartida (`rdp_drive`, canal `rdpdr`, `ironrdp-rdpdr-native`): una sola carpeta, con ruta completa, vista como la unidad «FrikiTerm». El servidor no es de confianza: las rutas se resuelven dentro de la carpeta (sin `..`, sin rutas absolutas y sin seguir enlaces simbólicos; en Windows, sin puntos de reanálisis). Por defecto es de solo lectura: como la implementación de Unix de IronRDP no tiene ese modo, `friki-rdp` filtra antes las peticiones (crear, sobrescribir, escribir, renombrar, borrar, bloquear y los IOCTL se rechazan). Con `rdp_drive_write = true` se permite escribir. Límites: un enlace duro que ya esté en la carpeta apunta al mismo fichero que su original; en macOS no se distinguen los montajes del mismo sistema de ficheros. Sin unidad ni sonido, los canales ni se anuncian (con unidad y sin sonido se anuncia un `rdpsnd` mudo, porque Windows lo exige para `rdpdr`).
- Cursor remoto: el servidor manda el puntero (color de 1 a 32 bpp, máscaras AND/XOR, hasta 384×384; IronRDP lo decodifica a RGBA) y la vista lo aplica como `cursor: url(...) hx hy` sobre el canvas; por defecto = cursor normal, oculto = `none`. Cada imagen viaja una vez por `id` (la caché del servidor se reutiliza sin reenviar). Escala: si el canvas se ajusta a la ventana, el cursor se rasteriza a esa misma escala; el navegador ignora cursores de más de 128×128, así que se reduce a ese tope (si no se puede rasterizar, cursor normal). La posición que manda el servidor se ignora (una WebView no mueve el puntero del sistema). Probado contra `ironrdp-server`, no contra Windows.
- Fuera del prototipo: Kerberos, micrófono, pasarela, `.rdp`, varios monitores, escala de pantalla (`desktop_scale_factor`) y portapapeles de ficheros o imágenes. No se ha probado contra Windows: el cambio de resolución y el portapapeles se probaron solo contra `ironrdp-server`; que `readText` pida permiso al volver el foco depende de cada WebView y no se ha comprobado.

### Llavero y snippets

- `keys_list() -> Vec<KeyInfo { path, algorithm, comment, fingerprint, encrypted }>`: recorre los `*.pub` de `~/.ssh` y de `config_dir/keys`, solo datos públicos. Los `*-cert.pub` (certificados de usuario) no se listan como claves.
- Certificados de usuario OpenSSH: junto a cada clave de `identity_files` se busca `<clave>-cert.pub` y, si es de esa clave, se ofrece antes que la clave sola (como OpenSSH). `certificate_files` (o `CertificateFile` al importar `ssh_config`) añade otros; se asocian por la clave pública. Los certificados cargados en el agente también se ofrecen. Los de RSA no se han probado.
- `key_generate(name, comment, passphrase: Option<Zeroizing<String>>) -> KeyInfo` (Ed25519 en `keys_dir`).
- `key_import() -> Option<KeyInfo>`: diálogo en Rust; copia con permisos 0600.
- `key_install(conn, key_path) -> bool`: `key_path` tiene que ser uno de los que devuelve `keys_list`.
- `snippets_list() -> Vec<Snippet { name, command }>`, `snippets_save(Vec<Snippet>)` (`config_dir/snippets.toml`). Enviar un snippet a varias sesiones es un bucle de `term_write` en la UI.

#### Barras de botones

- `ButtonBar { name, buttons: Vec<ButtonRef> }`, `ButtonRef { label, snippet, text, newline }` (`snippet` vacío = el botón envía `text`; `text` se omite del TOML si está vacío). `buttonbars_list() -> Vec<ButtonBar>`, `buttonbars_save(Vec<ButtonBar>)` (`config_dir/buttonbars.toml`, `[[bar]]` con `[[bar.buttons]]`, escritura atómica como los snippets).
- Validación en Rust (`check_button_bars`, espejo de `validateButtonBars` en `lib/buttonbar-logic.ts`): nombres de barra no vacíos, únicos y de hasta 64 caracteres; etiquetas no vacías y, en cada botón, un snippet o un texto propio de hasta 1024 caracteres (los escapes los valida solo la UI); máximo 50 barras y 100 botones por barra. El snippet no tiene que existir: un botón cuyo snippet falta se muestra deshabilitado con aviso.
- Un botón se envía con `snippetBytes(command, newline)` a los destinos de `buttonTargets`: el panel activo y, con «Enviar a todos» activo en la pestaña, los demás paneles abiertos (la misma regla que la entrada de teclado, `broadcastTargets`).
- Texto propio: escapes `\r \n \t \e \\ \xHH`, interpretados en la UI (`unescapeText`); un escape mal formado deja el botón deshabilitado.
- Sin `buttonbars.toml`, `buttonbars_list` devuelve tres barras de ejemplo (Linux, Red, Docker) con texto propio (`example_bars` en `cmd/keys.rs`). Guardar, aunque sea una lista vacía, crea el fichero y los ejemplos dejan de aparecer.
- La última barra elegida se guarda en `localStorage` (`friki.buttonBar`), no en `desktop.toml`. Cada host puede fijar su barra en `SessionConfig.button_bar` (por nombre; la TUI lo ignora). Al cambiar de pestaña se muestra, por orden: la barra elegida a mano en esa pestaña, la del host del panel activo, la última usada y, si no, la primera. Un nombre que ya no existe se salta.

#### OTP

- `otp_list() -> Vec<OtpEntry>`. `OtpEntry` es el tipo de `friki_core::otp` tal cual (`{ id, label, issuer?, algorithm, digits, kind }`, con `kind` = `{ type: "totp", period }` o `{ type: "hotp", counter }`): no lleva secreto, así que no hay DTO aparte. Metadatos en `config_dir/otp.toml`.
- `otp_add(req: OtpAddReq) -> OtpEntry`, con `OtpAddReq` = `{ kind: "uri", uri }` o `{ kind: "manual", label, issuer: string | null, secret, digits, period, algorithm }` (a mano, solo TOTP). Es el único comando por el que viaja un secreto (webview → Rust). El secreto va al llavero del SO; no se devuelve ni aparece en ningún error.
- Validación en Rust antes de tocar el llavero (`cmd/otp.rs::check_entry`, espejo de `validateManual` en `lib/otp-logic.ts`): etiqueta de 1 a 64 caracteres, emisor de hasta 64, dígitos de 6 a 8, periodo de 1 a 300 s.
- `otp_remove(id)`: borra la entrada y su secreto del llavero.
- `otp_code(id) -> OtpCode { code, remaining, period }`: código actual. `remaining` son los segundos que quedan (`period` = 0 en HOTP). Es la única salida de material OTP hacia el webview y es intencionada: el código es para mostrarlo. En HOTP cada llamada avanza el contador, así que la UI solo la pide con «Generar». En TOTP la UI pide uno nuevo solo cuando el mostrado caduca (un tic por segundo, solo con la vista montada).
- Llavero y ficheros son bloqueantes: los comandos usan `spawn_blocking`.
- Host: `SessionConfig.otp?: { entry, prompt }` (`prompt` por defecto `"code"`). Lo consume `friki-session`: responde la pregunta keyboard-interactive que contenga `prompt` (sin distinguir mayúsculas), solo para el destino y nunca para un salto de ProxyJump. En la UI es «OTP (MFA)» en la pestaña Autenticación; sin entrada el campo se omite.
- UI: `components/OtpList.svelte`, dentro de la vista Llavero (copiar, generar en HOTP, borrar con confirmación y alta por URI o a mano); lógica pura en `lib/otp-logic.ts`.

### Metadatos de hosts

- `hosts_meta() -> Map<nombre, HostMeta { lastConnected?: i64 (s Unix), os?: string, connectCount: u32 }>` (`config_dir/desktop-hosts.toml`, atómico, sin secretos). Solo lectura: el backend anota `lastConnected`/`connectCount` al abrir con éxito un host guardado (`term_open`/`conn_open`) y detecta `os` una vez en segundo plano con `uname -s; cat /etc/os-release` por un canal exec de la misma conexión (plazo 5 s, fallos ignorados). `os`: `linux`, id de distro (`debian`, `ubuntu`, `alpine`, `rhel`, `fedora`, `arch`...), `macos`, `freebsd`/`openbsd`/`netbsd`, `windows`. `host_save` (renombrado) y `host_delete` mueven/borran la entrada.

### Ajustes y utilidades

- `settings_get() -> DesktopSettings`, `settings_save(DesktopSettings)` (`config_dir/desktop.toml`, escritura atómica). Campos camelCase: `theme` (system|light|dark), `fontFamily`, `fontSize` (8-32), `cursorStyle` (block|underline|bar), `cursorBlink`, `scrollback` (0-100000), `copyOnSelect`, `rightClick` (paste|menu), `confirmClose`, `restoreQuick` (bool, por defecto false), `language` (auto|es|en; ver [I18N.md](I18N.md)). Campos desconocidos o ausentes: se ignoran / valor por defecto; un fichero inválido da los valores por defecto. `settings_save` rechaza valores fuera de rango (`invalid`).
- `term_log_start(id) -> String`: empieza a registrar la salida de la terminal en `config_dir/logs/` (plantilla `%S-%D.log`, modo añadir, solo salida; `SessionLogger` de friki-term, que rechaza rutas fuera del directorio). Devuelve la ruta. `term_log_stop(id)` lo detiene; el registro también acaba al cerrarse la sesión.
- `reveal_path(path)`: muestra el fichero en el gestor de archivos (`open -R`, `explorer /select,`, `xdg-open` del directorio). Solo rutas existentes dentro de `config_dir/logs/` (tras resolver `..` y enlaces simbólicos); otras dan `invalid`.
- `open_url(url)`: abre en el navegador del SO; solo `http://` y `https://` (sin espacios ni caracteres de control). El webview no tiene permiso de opener.

### Redirecciones

- `fwd_list(conn) -> Vec<ForwardStatus { id, spec: Forward, listen, active, error }>`
- `fwd_start(conn, spec) -> ForwardStatus`: valida puertos y bind. Un bind que no sea de loopback lleva un aviso.
- `fwd_stop(conn, id)`
- Las redirecciones guardadas en el host se activan al conectar. Los interruptores solo afectan a la conexión en curso.

## Crate compartido `crates/friki-session`

Se extrae de friki-tui (y de friki-cli) para que TUI y GUI compartan la lógica:

| Hoy | En friki-session |
|---|---|
| `friki-tui/src/app.rs` `UiChannel::ask` | `trait Asker: Send + Sync + Clone { async fn ask(&self, p: Prompt) -> Option<Reply>; }` |
| `app.rs` `UiPrompter` | `Prompter<A: Asker>`, que implementa `AuthPrompter` |
| closure verificador de `app.rs` | `fn verifier<A>(asker, known_hosts)` |
| `app.rs` `open_ssh` | `connect_ssh(asker, &SessionConfig, known_hosts) -> Connection` y `open_ssh` (shell + redirecciones) |
| `app.rs` `open_stream` y `Opened` | `open_stream(asker, &SessionConfig, known_hosts, (cols, rows))`, donde `Opened.conn: Option<Arc<Connection>>` |
| `friki-tui/src/target.rs` (`tag`, `label`, `term_for`, `telnet_options`, `forward_label`) | se mueven aquí y la TUI los reexporta |
| `friki-cli/src/pubkey.rs` (`read_pubkey`, `key_id`, `with_key`, `add_key`) | `friki_session::pubkey` más `install(conn, línea) -> bool`; la CLI queda como envoltorio |

Los textos de los diálogos siguen en la TUI, cuyo `Asker` traduce `Prompt` a `Dialog`. En friki-core solo se añaden funciones: `config::delete_session`, `paths::keys_dir`, `paths::snippets_file`.

## UI

```
App.svelte
 ├ NavRail (Hosts · Ficheros · Llavero · Snippets · Redirecciones)
 ├ HostsView: búsqueda, árbol de carpetas > fila de host (doble clic conecta), HostForm en cajón (General | Auth | Terminal | Redirecciones | Serie)
 ├ Workspace: TabBar (+ conexión rápida) > Split (2 niveles, CSS grid) > TerminalPane (xterm + fit + webgl, ResizeObserver → term_resize) > ButtonBar (barra de botones bajo el terminal)
 ├ SftpView: FilePane local | FilePane remoto (arrastrar entre paneles; soltar desde el sistema → xfer_upload_paths), cola de transferencias
 ├ KeychainView · SnippetsView (+ SnippetRunner, ButtonBarEditor) · ForwardsView (interruptores por conexión abierta)
 └ PromptModal (cola FIFO; huella en monoespaciada; contraseña + «recordar») · avisos
```

- El estado vive en `lib/state.svelte.ts` (runes). `lib/api.ts` es el único sitio que llama a `invoke`. `lib/types.ts` copia a mano los DTO de Rust.
- El tema es `theme.css` con variables CSS: sigue `prefers-color-scheme` y se puede forzar con `[data-theme]`. El tema de xterm lee las mismas variables.
- Fuera de v1: log de sesión, keymap y TN3270 (devuelve `unsupported`).

## Seguridad

- **CSP:** `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; font-src 'self'; connect-src ipc: http://ipc.localhost; object-src 'none'; base-uri 'none'; form-action 'none'; frame-src 'none'`.
- **Configuración de Tauri:** `withGlobalTauri: false` (sin `freezePrototype`: xterm.js asigna `toString` en objetos y con el prototipo congelado la UI no arranca), sin URLs remotas y sin devtools en release.
- **Capacidades:** una sola, `capabilities/main.json`, con los comandos de la app (lista blanca de build.rs) y `core:event:allow-listen`/`allow-unlisten` (solo para el drag & drop). Sin `fs`, `shell` ni `dialog`.
- **Validación en Rust de todo lo que llega:** nombres, puertos, bind, que los id existan, que la respuesta coincida con el tipo de prompt, rutas vía `LocalFs`, y que `key_path` esté en `keys_list`.
- **Secretos:** se deserializan directamente a `Zeroizing`.

## Pruebas y CI

- **Rust:** los comandos son envoltorios finos sobre `fn op(&AppState, …)`, así que se prueban sin el runtime de Tauri: validación, registro de prompts (tipo equivocado, doble respuesta, plazo), `keys_list`, redirecciones, y `Target::Local` con `echo hi`.
- **friki-session:** pruebas con un `Asker` falso, y SSH con las variables `FRIKI_TEST_*`.
- **UI:** `npm run check` (svelte-check), `npm run build` y vitest (árbol de carpetas y filtro de búsqueda).
- **CI:** `.github/workflows/desktop.yml` en ubuntu y macOS:
  1. En Linux, `apt install libwebkit2gtk-4.1-dev librsvg2-dev`.
  2. `npm ci && npm run check && npm run build && npm audit --omit=dev --audit-level=high`.
  3. En `src-tauri`: fmt, clippy `-D warnings`, test y `cargo deny check`.
  4. La UI se compila antes que cargo, porque `generate_context!` necesita `frontendDist`.
  5. Solo corre si cambian `apps/desktop/**`, `crates/**` o `Cargo.lock` (no los `*.md`), no con etiquetas, cancela la ejecución anterior de la misma rama (salvo en `main`) y usa caché de Rust (se guarda solo en `main`).

## Reparto

- **Oleada 1:**
  - T0: andamiaje y contrato (dto, error, state, comandos como stubs `unsupported`, configuración, types.ts, api.ts, esqueleto de App).
  - T1: friki-session.
- **Oleada 2:**
  - T2: backend de hosts, terminal, conexiones y prompts.
  - T3: backend de SFTP, llavero, snippets y redirecciones.
  - T4: UI de shell, hosts y terminal.
  - T5: UI de SFTP, llavero, snippets y redirecciones.
  - T6: CI y documentación.
- **Oleada 3:** integración con `cargo tauri dev` contra el sshd de pruebas.

Solo T0 toca `dto.rs`, `types.ts` y `api.ts`. Un cambio de contrato se pide al coordinador.

## Formulario de hosts (puertos serie, identidades)
- `serial_ports() -> Vec<SerialPortInfo { name, description }>`: lista de `friki_serial::list_ports` (igual que `friki serial list`). `description` es orientativa (USB, Bluetooth, Puerto COM) y puede ir vacía. Bloqueante en un hilo aparte.
- `pick_identity_file() -> Option<String>`: diálogo nativo en Rust (`tauri-plugin-dialog`) que empieza en `~/.ssh`. `None` si se cancela.
- Validación del formulario en `lib/hostForm.ts` (sin IPC; `npm test`). Replica `hosts::validate` y añade: puerto 1-65535, velocidad entero positivo (lista sugerida o personalizada), bits de datos 5-8, parada 1-2, timeout/reintentos enteros y destino de redirecciones. «Guardar» está desactivado hasta que el borrador es válido.
- Pestañas por protocolo: SSH (General, Autenticación, Terminal, Redirecciones), serie (General, Terminal, Serie), telnet/raw/telnet-tls (General, Terminal), shell local (General, Terminal). TN3270 no aparece.

### Terminal: pestañas, difusión y restauración (solo frontend)

- Menú «+» de la barra de pestañas: terminal local, conexión rápida (historial de 10 en `localStorage` `friki.quickHistory`) y hosts guardados con búsqueda.
- «Enviar a todos» (por pestaña, `Cmd/Ctrl+Shift+B`): la entrada de un panel se refleja en los demás paneles de la pestaña con sesión abierta; nunca en cerrados.
- Restauración: pestañas, divisiones y destinos se guardan en `localStorage` `friki.workspace.v1` (solo nombres de host guardados y Local; las conexiones rápidas únicamente con el ajuste `restoreQuick`). Al arrancar se ofrece «Restaurar sesiones anteriores»; no reconecta solo.
