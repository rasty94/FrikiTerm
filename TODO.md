# FrikiTerm: TODO

Cliente SSH/terminal y transferencia de archivos en Rust, inspirado en las capacidades de clientes como SecureCRT/SecureFX y Termius.

## Estado (2026-11-25)

**Fases 1 a 5 hechas.** 392 pruebas (más 51 con la feature `legacy`), incluidas las de integración contra OpenSSH y telnetd reales en Docker; `cargo deny` y `cargo audit -D warnings` limpios; CI en Linux, macOS, Windows, MSRV 1.89 y `legacy`. Cuatro pasadas de revisión (corrección con Opus y seguridad con Fable, tras la fase 1 y al final), con todos los hallazgos altos y medios corregidos.

- **Fase 1**: SSH-2 (TUI y `exec`), claves, agente, `known_hosts`, algoritmos seguros con strict KEX, sesiones TOML, `ssh_config`, llavero, log con enmascarado, `keygen`.
- **Fase 2**: pestañas y paneles, atajos configurables (`config.toml`), perfiles y emulaciones (xterm, VT100, VT220, Linux, ANSI), temas, búsqueda, modo copia (portapapeles u OSC 52), selector por carpetas, emulador sin diferencias conocidas frente a xterm en el banco golden.
- **Fase 3**: SFTP, SCP (nombre esperado validado), FTP/FTPS; cola con paralelismo, reintentos, reconexión, reanudación sobre `.friki-part` y límite de ancho de banda; sincronización con filtros, conflictos y tope de borrados; CLI `ls/get/put/cp/sync/ftp`.
- **Fase 4**: ProxyJump, `-L/-R/-D`, reenvío de agente (solo en shell interactivo), exigir strict KEX, Telnet/TLS, RAW, serie, shell local, X/Y/Zmodem en paneles, scripting Rhai cancelable con sandbox, `pubkey-install` atómico.
- **Fase 5**: release firmada (cosign, atestación) tras tests/deny/audit, `.deb`, SHA256SUMS, man y completions, `docs/INSTALL.md`, licencias MIT/Apache-2.0.
- **Fase 6**: respuestas a consultas de la terminal (DSR/CPR/DA) y reenvío del ratón; agente SSH en Windows (pipes de OpenSSH y Pageant); PKCS#11 y GSSAPI (features opcionales); `sync --both` con caché (aborta si una raíz falta o queda vacía) y `cp` con varios orígenes; fecha local en el log; HTTP/S (solo lectura) y S3; servidor TFTP (`friki tftp-server`); Kermit; Wyse 50/60 y TVI 910/925; TN3270 (feature `tn3270`); fuzzing con `cargo-fuzz` de todos los parsers propios (job en CI); prueba negativa de strict KEX contra OpenSSH 9.5. 485 pruebas; revisión con Opus y hallazgos corregidos.

**Pendiente:**
- [ ] Probar a mano la TUI en Linux y Windows (en macOS probada a mano el 2026-11-25: funciona).
- [ ] Sin probar en real: puerto serie con hardware (la prueba con par PTY corre en el CI de Linux), FTP contra un servidor real, interoperabilidad Zmodem con `rz/sz` fuera del contenedor. (ConPTY sí se prueba en el CI de Windows.)
- [ ] Crear el entorno `release` con revisores y proteger los tags `v*` en GitHub (`docs/INSTALL.md` §5).
- [ ] Sin probar en real (fase 6): agente de Windows y reenvío (solo compila en el CI de Windows), PKCS#11 con un token y login SSH real, GSSAPI contra un KDC, TN3270 contra un host, S3 en la CI (MinIO solo en local), Kermit con C-Kermit solo en local.
- [ ] Los scripts Rhai no contestan a consultas DSR/DA del remoto (las respuestas se descartan, acotadas a 4 KiB).
- [ ] Revisar las excepciones de `deny.toml` / `.cargo/audit.toml` antes del 2027-05-25.

## 0. Reglas del proyecto

- [ ] **Sala limpia.** Se implementa desde RFC y documentación pública. No se copia ni se traduce código de ningún producto; solo se toma como referencia qué hace, a partir de su documentación pública. No hay nada de licencias, ofuscación ni credenciales ajenas.
- [ ] **Reutilizar antes que escribir.** Ninguna criptografía ni parser de protocolo propios si hay crate mantenido (ver sección 12).
- [ ] **Seguro por defecto.** Los puntos débiles conocidos de los clientes de referencia son requisitos negativos (sección 11).
- [ ] Licencia del repositorio decidida y declarada (`LICENSE`).
- [ ] CI: `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, `cargo deny`, `cargo audit`.
- [ ] MSRV fijada; builds para macOS (arm64/x86_64), Linux (x86_64/aarch64) y Windows (x86_64).

## 1. Decisiones abiertas (resolver antes de la fase 2)

- [ ] **Interfaz:** TUI (ratatui) primero, GUI después (egui/Tauri) o solo CLI+TUI. Recomendación: TUI, porque el núcleo es el mismo y se valida antes.
- [ ] **Scripting:** Lua, Rhai o Python embebido. SecureCRT usa Python; un Python embebido arrastra su ciclo de CVEs.
- [ ] **Formato de configuración:** TOML por sesión, o directorio de sesiones compatible con `~/.ssh/config`.
- [ ] **Alcance de compatibilidad:** ¿importar sesiones de SecureCRT/OpenSSH? ¿qué se considera "compatible"?

## 2. Núcleo SSH-2

- [ ] Conexión, transporte y canales sobre un crate SSH existente (p. ej. `russh`); sin pila propia.
- [ ] **KEX:** curve25519-sha256 (y @libssh.org), ECDH NIST P-256/384/521, DH grupo 14-18 sha256/512, group-exchange-sha256.
- [ ] **Cifrados:** AES-GCM, AES-CTR, ChaCha20-Poly1305.
- [ ] **MAC:** HMAC-SHA2 (con variantes etm).
- [ ] **Claves de host y de usuario:** Ed25519, ECDSA (P-256/384/521), RSA con rsa-sha2-256/512; certificados OpenSSH.
- [ ] **Strict KEX** (mitigación Terrapin) y `ext-info`.
- [ ] Autenticación: password, publickey, keyboard-interactive, agente (`SSH_AUTH_SOCK`/Pageant/OpenSSH agent), GSSAPI (opcional, fase 4), PKCS#11 (opcional, fase 4).
- [ ] Orden de métodos configurable y número máximo de intentos explícito (SecureCRT no lo documenta: no se pudo escribir).
- [ ] Compresión `zlib@openssh.com` opcional, desactivada por defecto.
- [ ] Verificación de claves de host: `known_hosts` propio y compatible con OpenSSH, avisos ante cambio de clave, nunca aceptar en silencio.
- [ ] Reenvío de puertos local/remoto/dinámico (SOCKS), X11 y agente (opt-in).
- [ ] Keepalive, reconexión y timeouts configurables.
- [ ] Jump hosts / ProxyJump y proxy HTTP/SOCKS.
- [ ] Algoritmos heredados (3DES, CBC, SHA-1, DH group1, DSA, RC4) **fuera por defecto**; solo accesibles con una opción explícita por sesión que lo registre en el log.

## 3. Terminal

- [ ] Emulación basada en un crate existente (`alacritty_terminal`, `vt100` o `termwiz`); valorar cobertura antes de escribir nada.
- [ ] Emulaciones objetivo: xterm-256color, VT100/102/220, ANSI, Linux, SCO ANSI; después Wyse 50/60 y TVI si hay demanda.
- [ ] TN3270 como módulo opcional y aparte.
- [ ] Teclado: mapeo configurable, teclas de función, modos de aplicación, bracketed paste.
- [ ] Colores, fuentes, conjuntos de caracteres y UTF-8 correcto.
- [ ] Pestañas, paneles divididos, buscar en el buffer, scrollback configurable.
- [ ] Registro de sesión con variables en el nombre. **Enmascarado de contraseñas en el log** (requisito negativo: SecureCRT no lo documenta).

## 4. Otros tipos de sesión

- [ ] Local shell (pty).
- [ ] Telnet (NAWS, LFLOW, SGA, terminal type) y Telnet sobre TLS con verificación activa.
- [ ] Puerto serie: baud, paridad, bits, parada, control de flujo XON/XOFF y RTS/CTS (DTR/DSR no existe en macOS/Linux.
- [ ] RAW (host y puerto).
- [ ] Transferencia en terminal: Xmodem, Ymodem, Zmodem; Kermit opcional.

## 5. Transferencia de archivos

- [ ] SFTP y SCP; FTP y FTPS (verificación de certificado activa); HTTP/S; S3 (SigV4, STS, token de sesión) como opcional.
- [ ] OneDrive **no** es un protocolo del producto de referencia; no se implementa.
- [ ] Cola de transferencias: pausar, reanudar (ahora/luego/nunca), reintentos, reconexión, paralelismo y límite de ancho de banda.
- [ ] Sincronización de carpetas con comparación de directorios y filtros; caché de directorios (SQLite, esquema simple: `config` y `direntries`).
- [ ] Servidor TFTP opcional.

## 6. CLI y automatización

- [ ] Binario principal `friki` con subcomandos: `ssh`, `sftp`, `scp`, `keygen`, `pubkey-assist`, `sync`.
- [x] Códigos de salida **que funcionen** y estén documentados: 0 / 250 uso / 251 red / 252 autenticación / 253 clave de host / 254 otros (`ARCHITECTURE.md`). El esquema 100-400 de `sfxcl` no cabe en 8 bits en Unix, y el ejemplo `if not errorlevel 0` de su manual no detecta fallos nunca.
- [ ] Salida `--json` para scripts.
- [ ] Generación de claves (Ed25519 por defecto) y gestión de claves públicas.

## 7. Scripting

- [ ] Lenguaje decidido (sección 1) y API pública mínima equivalente: `Application`, `Session`, `Screen`, `Tab`, `FileTransfer`, `Dialog`, `GlobalConfiguration`, `SessionConfiguration`.
- [ ] Operaciones de pantalla: `Send`, `WaitForString(s)`, `ReadString`, `Get`, lectura de coordenadas; con timeouts obligatorios.
- [ ] Sandbox: sin red ni disco por defecto; permisos explícitos por script.
- [ ] Sin ejemplos con contraseñas literales ni HTML sin sanear.

## 8. Sesiones y configuración

- [ ] Gestor de sesiones (carpetas, plantillas, herencia de opciones).
- [ ] Contraseñas y passphrases en el llavero del sistema (Keychain, Secret Service, Credential Manager); nunca en texto plano ni con cifrado propio.
- [ ] Importar `~/.ssh/config` y `known_hosts`; exportar a OpenSSH.
- [ ] Configuración con esquema versionado y migraciones.

## 9. TLS

- [ ] `rustls` por defecto; sin SSLv3 ni TLS 1.0/1.1; mínimo TLS 1.2.
- [ ] Verificación de certificado **siempre** con comprobación de hostname; sin nombre de destino vacío que la omita.
- [ ] SNI y ALPN activados.
- [ ] Revocación (OCSP/CRL) opcional y configurable.

## 10. Pruebas

- [ ] Unitarias por módulo y de integración contra un `sshd` real (OpenSSH) en contenedor.
- [ ] Servidores de prueba con algoritmos concretos: debe fallar al negociar uno débil.
- [ ] Fuzzing (`cargo-fuzz`) de los parsers que escribamos (secuencias de escape, Zmodem, formato de sesiones).
- [ ] Prueba específica de strict KEX y de cambio de clave de host.
- [ ] Pruebas de terminal con *golden files* de secuencias conocidas (vttest).

## 11. Requisitos negativos: lo que el producto de referencia hace peor o no documenta

- [ ] Hostname TLS no comprobado con destino vacío: aquí es imposible.
- [ ] Mínimo de versión TLS decidido por flags del llamador: aquí es una constante.
- [ ] Algoritmos débiles registrados en el código (RC4, 3DES, CBC, MD5, SHA-1, DH group1, DSA) sin garantía de que estén desactivados por defecto: aquí **nunca se ofrecen** salvo `legacy_algorithms` con `--features legacy`, y una prueba falla si la lista segura contiene `none`, `-cbc`, `sha1`, `md5`, `group1` o `dss`. Nota: `russh` compila siempre CBC, SHA-1 y DH group1; la feature `legacy` solo añade 3DES y DSA, así que la barrera es la lista ofrecida, no la compilación.
- [ ] Librerías propias con RELRO parcial: compilar con RELRO completo, PIE y `-C control-flow-guard` en Windows.
- [ ] Dependencias fuera de soporte empaquetadas (Python 2.7, zlib 1.2.11: `cargo deny` bloquea las vulnerables y sin mantenimiento.
- [ ] Ejecutable sin firma por binario en Linux: firmar releases (cosign) y publicar SHA-256.
- [ ] `Depends:` incompleto en el `.deb`: empaquetado con dependencias completas o estático.
- [ ] Scripts de instalación que no verifican nada: sin scripts de mantenedor ni ejecución como root.

## 12. Dependencias candidatas (a validar con `cargo deny`)

| Necesidad | Candidato |
|---|---|
| SSH | `russh`, `russh-keys` (alternativa: `ssh2` si se acepta libssh2) |
| SFTP | `russh-sftp` |
| Async | `tokio` |
| TLS | `rustls`, `webpki-roots` / `rustls-native-certs` |
| TUI | `ratatui`, `crossterm` |
| Emulador de terminal | `alacritty_terminal`, `vt100`, `termwiz` |
| Serie | `serialport` |
| PTY | `portable-pty` |
| Claves/agente | `ssh-key`, `keyring` |
| Config | `serde`, `toml` |
| CLI | `clap` |
| SQLite | `rusqlite` |
| Scripting | `mlua` o `rhai` (según la decisión de la sección 1) |

## 13. Fases

1. **MVP:** SSH-2 interactivo, claves Ed25519/RSA, `known_hosts`, TUI con una pestaña, sesiones en TOML.
2. **Terminal completo:** pestañas, paneles, emulaciones, registro con enmascarado.
3. **Transferencia:** SFTP/SCP, cola, sincronización, FTP/FTPS.
4. **Extras:** scripting, serie, Telnet, Zmodem, GSSAPI/PKCS#11, jump hosts.
5. **Empaquetado:** releases firmadas, instaladores, documentación.

## 14. Criterios de aceptación globales

- [ ] Se conecta a un OpenSSH reciente y a uno antiguo (con `--features legacy`) con los algoritmos documentados.
- [ ] Ninguna opción de seguridad se degrada en silencio; toda excepción queda en el log.
- [ ] `cargo audit` y `cargo deny` limpios en CI.
- [ ] Cada requisito de este fichero enlaza a su prueba o a su issue.

## 15. Pendientes (añadidos 2026-12-13)

- [x] **OTP integrado** (v0.1.1; falta probar contra el llavero real de macOS): generador TOTP (RFC 6238) y HOTP (RFC 4226) con el secreto guardado en el llavero, nunca en el TOML de la sesión. Alta por URI `otpauth://` o secreto Base32; vista con el código y la cuenta atrás; copiar al portapapeles.
- [x] **OTP ligado a un host con MFA** (v0.1.1; solo al destino, nunca a un salto de ProxyJump; falta probar contra un servidor con MFA real): asociar una entrada OTP a una sesión y responder solo el prompt de keyboard-interactive que coincida (patrón configurable, p. ej. `Verification code`); la contraseña sigue por su prompt. Nunca registrar el código en el log. Opt-in por host.
- [x] **Barras de botones con comandos rápidos** (v0.1.1, con barra por defecto por sesión, botones con texto propio y barras de ejemplo): varias barras con nombre, botones que envían texto/comandos (con `\r` y secuencias de escape) a la pestaña activa o a todas (difusión), selector de barra visible, y barra por defecto asignable por sesión. Reutilizar los snippets existentes y su validación (`validateSnippets`).

## 16. Android (v0.1.2, añadido 2026-12-14)

Alcance: cliente SSH/SFTP con OTP sobre Tauri v2. Sin terminal local ni puerto serie en esta versión.

- [x] **Spike** (rama `spike/android`, 2026-12-14): APK de depuración para `aarch64` que arranca en el emulador (API 35) y muestra la UI; el backend responde. Lo que hizo falta:
  - El crate de Desktop pasa a lib + bin (`friki_desktop_lib::run` con `tauri::mobile_entry_point`).
  - `pick_folder` no existe en móvil: `#[cfg(mobile)]` lo responde como cancelado.
  - Gradle 8.14 no admite el JDK 27: compilar con `JAVA_HOME=$(/usr/libexec/java_home -v 17)`. `ANDROID_HOME` y `NDK_HOME` (NDK 28.2) deben estar definidos.
  - Todo el árbol de crates compila para Android, también `keyring`, `serialport` y `portable-pty`; que compile no significa que funcione.
  - `keyring` 3.6 en Android usa el almacén **mock** (en memoria): los secretos se pierden sin error. Hasta tener Keystore, en Android hay que fallar de forma explícita al guardar un secreto.
  - `gen/android` se versiona (lo recomienda Tauri); el resto de `src-tauri/gen` sigue ignorado. Icono del lanzador con la mascota y fondo adaptativo `#1D2026`.
  - APK universal de depuración: 287 MB (sin optimizar ni recortar ABIs); el de release será mucho menor, sin medir.
  - Sin probar: conexión SSH real desde Android. `config_dir` resuelto después (ver el punto siguiente).
- [x] **Secretos en Android Keystore** (2026-12-14): en Android, `secrets.rs` usa `keyring-core` con `android-native-keyring-store` 2.0 (de los mantenedores de `keyring`); en escritorio sigue `keyring` 3, sin tocar los secretos guardados. Cada secreto va cifrado con una clave AES del Keystore en `SharedPreferences`. Tauri no inicia `ndk-context`: lo hace `MainActivity` con el puente `io.crates.keyring.Keyring` (en `gen/android`). La configuración va al directorio privado de la app (`paths::set_config_dir` desde el `setup` de Tauri). Probado en el emulador (API 35): alta de OTP, código correcto antes y después de matar la app, y el secreto no aparece en claro en ningún fichero. Sin probar en un dispositivo físico ni con autenticación de usuario (huella/PIN) para abrir el almacén.
- [x] **Desactivar en Android** (2026-12-14): puerto serie (`serial_ports` y abrir una sesión serie, en `friki-session`), «Importar ~/.ssh/config» y «Mostrar» la carpeta del registro (`reveal_path`) devuelven `unsupported` («no disponible en Android»). La UI los oculta con `isAndroid()` (por `userAgent`); un host serie ya guardado conserva su protocolo al editarlo. Prueba e2e con `userAgent` de Android y comprobado en el emulador. La terminal local se queda: funciona (`/system/bin/sh`).
- [x] **Enlaces y claves en Android** (2026-12-14): `open_url` usa `tauri-plugin-opener` (solo en Android; en escritorio sigue igual) y un toque corto sobre una URL del terminal la abre (el addon de xterm necesita pasar el ratón por encima; con el dedo lo hace `TerminalPane`, y el addon ignora los toques para no abrirla dos veces). `key_import` y «Elegir archivo…» del host leen el `content://` con `tauri-plugin-fs` y copian la clave a `keys/` (0600, con su `.pub`); el nombre sale de la URI o es `clave`, `clave-2`… Probado en el emulador: Chrome abre la URL, la clave importada es idéntica y con la misma huella. Excepción en `apps/desktop/src-tauri/deny.toml` para zbus (Linux) de tauri-plugin-opener, que solo se compila para Android.
- [x] **Prueba SSH real desde Android** (2026-12-14): emulador (API 35) contra el OpenSSH de `scripts/test-sshd.sh` en `10.0.2.2:2222`. Host creado desde la UI; huella de la host key igual a la de `ssh-keyscan` y guardada en known_hosts (la segunda vez no pregunta); contraseña por keyboard-interactive; clave pública sola (clave copiada a `keys/` con `run-as`); teclado de Gboard, ráfagas de `adb input text` y Ctrl+C desde las teclas extra. Dos fallos encontrados y arreglados: `termWrite` lanzaba cada escritura sin esperar a la anterior y las teclas rápidas llegaban desordenadas (también en escritorio; ahora en cola por terminal, `api.test.ts`), y `keys_list` fallaba con «sin directorio personal» (ahora se salta `~/.ssh` si no hay). Sin probar: dispositivo físico, red real (Wi-Fi/datos), cambio de red con la sesión abierta.
- [ ] **SFTP en Android** (fuera de la beta 0.1.2, que es solo SSH): el panel local usa `home()`, que en Android no existe, y elegir carpeta devuelve `None`. Diseñar descargas/subidas con el directorio de la app y el selector o compartir del sistema.
- [x] **Nombre de las claves importadas en Android** (2026-12-14): ni dialog ni fs devuelven el nombre, así que hay un plugin Kotlin propio (`NamePlugin.kt`, `getDisplayName` con `OpenableColumns.DISPLAY_NAME`) registrado desde Rust; si falla, se usa el nombre de la URI como antes. Mismo plugin: `moveTaskToBack` (`app_to_back`). Sin probar en el emulador. Probado en el emulador (API 35): `id_ed25519` elegido desde «Recientes» se importa como `id_ed25519`, no como `clave`.
- [x] **UI móvil** (2026-12-14): por ancho (≤ 640 px), sin detectar la plataforma. Navegación inferior, márgenes de las barras del sistema (`viewport-fit=cover` y `safe-area-inset`), hosts en una columna, cabeceras que se parten y sin paneles divididos. Teclas extra (Ctrl fijado, Esc, Tab, flechas con el modo DECCKM, Inicio/Fin y símbolos) sobre la barra de botones, con pantalla táctil o ventana estrecha; no quitan el foco al terminal. Con el teclado en pantalla abierto la app se ajusta al `visualViewport` (Android 15 en edge-to-edge no redimensiona la WebView) y oculta la navegación. Pruebas: `e2e/mobile.spec.ts` (ninguna vista se sale de 360 px; teclas extra y Ctrl) y `extrakeys.test.ts`; probado en el emulador (API 35) con Gboard: Ctrl+C, flecha arriba y el teclado sin cerrarse. Sin probar en tableta ni en horizontal.
- [x] **Botón atrás y sin SFTP** (2026-12-14): `onBackButtonPress` (necesita `core:app:allow-register-listener` en las capabilities; sin él falla en silencio) cierra el diálogo abierto, vuelve a Hosts o, en Hosts, manda la app al fondo con `moveTaskToBack` (comando `app_to_back` del mismo `NamePlugin`), sin cortar nada por sí mismo. SFTP oculto en Android (navegación, menú del host, atajo) y `sftp_open` devuelve `unsupported`. Probado en el emulador.
- [x] **Sesiones en segundo plano** (2026-12-15): servicio en primer plano `KeepAliveService` (tipo `specialUse`, notificación «N sesiones abiertas») mientras haya terminales abiertas; lo arranca y para Rust al dar de alta y de baja cada terminal. Comprobado en el emulador (API 35): 75 s en segundo plano con el cortafuegos activo y la sesión sigue viva; cerrar la última pestaña para el servicio y quita la notificación; quitar la app de Recientes cierra las sesiones; el permiso de notificaciones se pide al abrir la primera. Al probarlo salió un error de v0.1.0: cerrar una pestaña no cerraba su sesión (arreglado, con test e2e). Sin probar en un móvil físico ni con ahorro de batería agresivo de fabricante.
- [ ] **Release** (APK en GitHub Releases como beta solo SSH, decidido 2026-12-14): hecho en el repo: job `build-android` en `release.yml` (APK `aarch64` de release, NDK 28.2, JDK 17, firmado con `keystore.properties` leído por `gen/android/app/build.gradle.kts`, entrada `FrikiTerm_<versión>_android-aarch64.apk` en SHA256SUMS, cosign y atestación) y sección Android en `docs/INSTALL.md`. Falta, acción del dueño: crear el keystore y los 4 secretos `ANDROID_*` en el entorno `release` (pasos en `docs/INSTALL.md`), y comprobar el job en una release real. Beta solo SSH; Play Store, más adelante.
- [x] **Android en CI** (2026-12-14): job `android` en `desktop.yml` con `cargo clippy --target aarch64-linux-android -- -D warnings`, NDK 28.2 instalado con `sdkmanager` (la imagen de Ubuntu trae la 27.3 por defecto). Pasa `actionlint`; sin ejecutar en GitHub hasta el próximo push. No compila el APK (Gradle/Kotlin): eso irá con el job de release.
