# FrikiTerm: DONE

Lo hecho, sacado de `TODO.md` con su texto original.

## Fases 1 a 6

- **Fase 1**: SSH-2 (TUI y `exec`), claves, agente, `known_hosts`, algoritmos seguros con strict KEX, sesiones TOML, `ssh_config`, llavero, log con enmascarado, `keygen`.
- **Fase 2**: pestañas y paneles, atajos configurables (`config.toml`), perfiles y emulaciones (xterm, VT100, VT220, Linux, ANSI), temas, búsqueda, modo copia (portapapeles u OSC 52), selector por carpetas, emulador sin diferencias conocidas frente a xterm en el banco golden.
- **Fase 3**: SFTP, SCP (nombre esperado validado), FTP/FTPS; cola con paralelismo, reintentos, reconexión, reanudación sobre `.friki-part` y límite de ancho de banda; sincronización con filtros, conflictos y tope de borrados; CLI `ls/get/put/cp/sync/ftp`.
- **Fase 4**: ProxyJump, `-L/-R/-D`, reenvío de agente (solo en shell interactivo), exigir strict KEX, Telnet/TLS, RAW, serie, shell local, X/Y/Zmodem en paneles, scripting Rhai cancelable con sandbox, `pubkey-install` atómico.
- **Fase 5**: release firmada (cosign, atestación) tras tests/deny/audit, `.deb`, SHA256SUMS, man y completions, `docs/INSTALL.md`, licencias MIT/Apache-2.0.
- **Fase 6**: respuestas a consultas de la terminal (DSR/CPR/DA) y reenvío del ratón; agente SSH en Windows (pipes de OpenSSH y Pageant); PKCS#11 y GSSAPI (features opcionales); `sync --both` con caché (aborta si una raíz falta o queda vacía) y `cp` con varios orígenes; fecha local en el log; HTTP/S (solo lectura) y S3; servidor TFTP (`friki tftp-server`); Kermit; Wyse 50/60 y TVI 910/925; TN3270 (feature `tn3270`); fuzzing con `cargo-fuzz` de todos los parsers propios (job en CI); prueba negativa de strict KEX contra OpenSSH 9.5. 485 pruebas; revisión con Opus y hallazgos corregidos.

## 6. CLI y automatización

- [x] Códigos de salida **que funcionen** y estén documentados: 0 / 250 uso / 251 red / 252 autenticación / 253 clave de host / 254 otros (`ARCHITECTURE.md`). El esquema 100-400 de `sfxcl` no cabe en 8 bits en Unix, y el ejemplo `if not errorlevel 0` de su manual no detecta fallos nunca.

## 15. Pendientes añadidos el 2026-12-13

- [x] **OTP integrado** (v0.1.1; falta probar contra el llavero real de macOS): generador TOTP (RFC 6238) y HOTP (RFC 4226) con el secreto guardado en el llavero, nunca en el TOML de la sesión. Alta por URI `otpauth://` o secreto Base32; vista con el código y la cuenta atrás; copiar al portapapeles.
- [x] **OTP ligado a un host con MFA** (v0.1.1; solo al destino, nunca a un salto de ProxyJump; falta probar contra un servidor con MFA real): asociar una entrada OTP a una sesión y responder solo el prompt de keyboard-interactive que coincida (patrón configurable, p. ej. `Verification code`); la contraseña sigue por su prompt. Nunca registrar el código en el log. Opt-in por host.
- [x] **Barras de botones con comandos rápidos** (v0.1.1, con barra por defecto por sesión, botones con texto propio y barras de ejemplo): varias barras con nombre, botones que envían texto/comandos (con `\r` y secuencias de escape) a la pestaña activa o a todas (difusión), selector de barra visible, y barra por defecto asignable por sesión. Reutilizar los snippets existentes y su validación (`validateSnippets`).

## 16. Android (v0.1.2)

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
- [x] **Nombre de las claves importadas en Android** (2026-12-14): ni dialog ni fs devuelven el nombre, así que hay un plugin Kotlin propio (`NamePlugin.kt`, `getDisplayName` con `OpenableColumns.DISPLAY_NAME`) registrado desde Rust; si falla, se usa el nombre de la URI como antes. Mismo plugin: `moveTaskToBack` (`app_to_back`). Sin probar en el emulador. Probado en el emulador (API 35): `id_ed25519` elegido desde «Recientes» se importa como `id_ed25519`, no como `clave`.
- [x] **UI móvil** (2026-12-14): por ancho (≤ 640 px), sin detectar la plataforma. Navegación inferior, márgenes de las barras del sistema (`viewport-fit=cover` y `safe-area-inset`), hosts en una columna, cabeceras que se parten y sin paneles divididos. Teclas extra (Ctrl fijado, Esc, Tab, flechas con el modo DECCKM, Inicio/Fin y símbolos) sobre la barra de botones, con pantalla táctil o ventana estrecha; no quitan el foco al terminal. Con el teclado en pantalla abierto la app se ajusta al `visualViewport` (Android 15 en edge-to-edge no redimensiona la WebView) y oculta la navegación. Pruebas: `e2e/mobile.spec.ts` (ninguna vista se sale de 360 px; teclas extra y Ctrl) y `extrakeys.test.ts`; probado en el emulador (API 35) con Gboard: Ctrl+C, flecha arriba y el teclado sin cerrarse. Sin probar en tableta ni en horizontal.
- [x] **Botón atrás y sin SFTP** (2026-12-14): `onBackButtonPress` (necesita `core:app:allow-register-listener` en las capabilities; sin él falla en silencio) cierra el diálogo abierto, vuelve a Hosts o, en Hosts, manda la app al fondo con `moveTaskToBack` (comando `app_to_back` del mismo `NamePlugin`), sin cortar nada por sí mismo. SFTP oculto en Android (navegación, menú del host, atajo) y `sftp_open` devuelve `unsupported`. Probado en el emulador.
- [x] **Sesiones en segundo plano** (2026-12-15): servicio en primer plano `KeepAliveService` (tipo `specialUse`, notificación «N sesiones abiertas») mientras haya terminales abiertas; lo arranca y para Rust al dar de alta y de baja cada terminal. Comprobado en el emulador (API 35): 75 s en segundo plano con el cortafuegos activo y la sesión sigue viva; cerrar la última pestaña para el servicio y quita la notificación; quitar la app de Recientes cierra las sesiones; el permiso de notificaciones se pide al abrir la primera. Al probarlo salió un error de v0.1.0: cerrar una pestaña no cerraba su sesión (arreglado, con test e2e). Sin probar en un móvil físico ni con ahorro de batería agresivo de fabricante.
- [x] **Android en CI** (2026-12-14): job `android` en `desktop.yml` con `cargo clippy --target aarch64-linux-android -- -D warnings`, NDK 28.2 instalado con `sdkmanager` (la imagen de Ubuntu trae la 27.3 por defecto). Pasa `actionlint`; sin ejecutar en GitHub hasta el próximo push. No compila el APK (Gradle/Kotlin): eso irá con el job de release.
- [x] **Release** (APK en GitHub Releases como beta solo SSH, decidido 2026-12-14): hecho en el repo: job `build-android` en `release.yml` (APK `aarch64` de release, NDK 28.2, JDK 17, firmado con `keystore.properties` leído por `gen/android/app/build.gradle.kts`, entrada `FrikiTerm_<versión>_android-aarch64.apk` en SHA256SUMS, cosign y atestación) y sección Android en `docs/INSTALL.md`. Falta, acción del dueño: crear el keystore y los 4 secretos `ANDROID_*` en el entorno `release` (pasos en `docs/INSTALL.md`), y comprobar el job en una release real. Beta solo SSH; Play Store, más adelante. Publicado en v0.1.2 (2026-12-15 12:28 UTC): `FrikiTerm_0.1.2_android-aarch64.apk` (17 MB), con su firma sigstore y su línea en SHA256SUMS.

## Repaso del 2026-12-15 (comprobado contra el código)

### Estado (2026-11-25)

- [x] Crear el entorno `release` con revisores y proteger los tags `v*` en GitHub (`docs/INSTALL.md` §5). (comprobado el 2026-12-15: entorno `release` con revisores obligatorios y ruleset activo para los tags `v*`)

### 0. Reglas del proyecto

- [x] Licencia del repositorio decidida y declarada (`LICENSE`).
- [x] CI: `cargo fmt --check`, `cargo clippy -D warnings`, `cargo test`, `cargo deny`, `cargo audit`.
- [x] MSRV fijada; builds para macOS (arm64/x86_64), Linux (x86_64/aarch64) y Windows (x86_64).

### 1. Decisiones abiertas (resolver antes de la fase 2)

- [x] **Interfaz:** TUI (ratatui) primero, GUI después (egui/Tauri) o solo CLI+TUI. Recomendación: TUI, porque el núcleo es el mismo y se valida antes.
- [x] **Scripting:** Lua, Rhai o Python embebido. SecureCRT usa Python; un Python embebido arrastra su ciclo de CVEs.
- [x] **Formato de configuración:** TOML por sesión, o directorio de sesiones compatible con `~/.ssh/config`.

### 2. Núcleo SSH-2

- [x] Conexión, transporte y canales sobre un crate SSH existente (p. ej. `russh`); sin pila propia.
- [x] **KEX:** curve25519-sha256 (y @libssh.org), ECDH NIST P-256/384/521, DH grupo 14-18 sha256/512, group-exchange-sha256.
- [x] **Cifrados:** AES-GCM, AES-CTR, ChaCha20-Poly1305.
- [x] **MAC:** HMAC-SHA2 (con variantes etm).
- [x] **Strict KEX** (mitigación Terrapin) y `ext-info`.
- [x] Autenticación: password, publickey, keyboard-interactive, agente (`SSH_AUTH_SOCK`/Pageant/OpenSSH agent), GSSAPI (opcional, fase 4), PKCS#11 (opcional, fase 4).
- [x] Orden de métodos configurable y número máximo de intentos explícito (SecureCRT no lo documenta: no se pudo escribir).
- [x] Verificación de claves de host: `known_hosts` propio y compatible con OpenSSH, avisos ante cambio de clave, nunca aceptar en silencio.
- [x] Algoritmos heredados (3DES, CBC, SHA-1, DH group1, DSA, RC4) **fuera por defecto**; solo accesibles con una opción explícita por sesión que lo registre en el log.

### 3. Terminal

- [x] Emulación basada en un crate existente (`alacritty_terminal`, `vt100` o `termwiz`); valorar cobertura antes de escribir nada.
- [x] TN3270 como módulo opcional y aparte.
- [x] Pestañas, paneles divididos, buscar en el buffer, scrollback configurable.
- [x] Registro de sesión con variables en el nombre. **Enmascarado de contraseñas en el log** (requisito negativo: SecureCRT no lo documenta).

### 4. Otros tipos de sesión

- [x] Local shell (pty).
- [x] Telnet (NAWS, LFLOW, SGA, terminal type) y Telnet sobre TLS con verificación activa.
- [x] Puerto serie: baud, paridad, bits, parada, control de flujo XON/XOFF y RTS/CTS (DTR/DSR no existe en macOS/Linux.
- [x] RAW (host y puerto).
- [x] Transferencia en terminal: Zmodem y Kermit en la TUI; en Desktop, enviar por Xmodem e Ymodem en sesiones serie. Recibir por Xmodem/Ymodem está en la biblioteca, sin interfaz.

### 5. Transferencia de archivos

- [x] SFTP y SCP; FTP y FTPS (verificación de certificado activa); HTTP/S; S3 (SigV4, STS, token de sesión) como opcional.
- [x] OneDrive **no** es un protocolo del producto de referencia; no se implementa.
- [x] Sincronización de carpetas con comparación de directorios y filtros; caché de directorios (SQLite, esquema simple: `config` y `direntries`).
- [x] Servidor TFTP opcional.

### 6. CLI y automatización

- [x] Binario principal `friki` con subcomandos: `ssh`, `sftp`, `scp`, `keygen`, `pubkey-assist`, `sync`. (hecho con otros nombres: `ssh`, `ls/get/put/cp` en lugar de `sftp`/`scp`, `pubkey-install`, `keygen`, `sync`)
- [x] Salida `--json` para scripts. (en los subcomandos de listado y transferencia)
- [x] Generación de claves (Ed25519 por defecto) y gestión de claves públicas.

### 7. Scripting

- [x] Operaciones de pantalla: `Send`, `WaitForString(s)`, `ReadString`, `Get`, lectura de coordenadas; con timeouts obligatorios.
- [x] Sandbox: sin red ni disco por defecto; permisos explícitos por script.
- [x] Sin ejemplos con contraseñas literales ni HTML sin sanear.

### 8. Sesiones y configuración

- [x] Contraseñas y passphrases en el llavero del sistema (Keychain, Secret Service, Credential Manager); nunca en texto plano ni con cifrado propio.

### 9. TLS

- [x] `rustls` por defecto; sin SSLv3 ni TLS 1.0/1.1; mínimo TLS 1.2.
- [x] Verificación de certificado **siempre** con comprobación de hostname; sin nombre de destino vacío que la omita.

### 10. Pruebas

- [x] Unitarias por módulo y de integración contra un `sshd` real (OpenSSH) en contenedor.
- [x] Fuzzing (`cargo-fuzz`) de los parsers que escribamos (secuencias de escape, Zmodem, formato de sesiones).
- [x] Prueba específica de strict KEX y de cambio de clave de host.
- [x] Pruebas de terminal con *golden files* de secuencias conocidas (vttest).

### 11. Requisitos negativos: lo que el producto de referencia hace peor o no documenta

- [x] Hostname TLS no comprobado con destino vacío: aquí es imposible.
- [x] Mínimo de versión TLS decidido por flags del llamador: aquí es una constante.
- [x] Algoritmos débiles registrados en el código (RC4, 3DES, CBC, MD5, SHA-1, DH group1, DSA) sin garantía de que estén desactivados por defecto: aquí **nunca se ofrecen** salvo `legacy_algorithms` con `--features legacy`, y una prueba falla si la lista segura contiene `none`, `-cbc`, `sha1`, `md5`, `group1` o `dss`. Nota: `russh` compila siempre CBC, SHA-1 y DH group1; la feature `legacy` solo añade 3DES y DSA, así que la barrera es la lista ofrecida, no la compilación.
- [x] Dependencias fuera de soporte empaquetadas (Python 2.7, zlib 1.2.11: `cargo deny` bloquea las vulnerables y sin mantenimiento.
- [x] Ejecutable sin firma por binario en Linux: firmar releases (cosign) y publicar SHA-256.
- [x] `Depends:` incompleto en el `.deb`: empaquetado con dependencias completas o estático.
- [x] Scripts de instalación que no verifican nada: sin scripts de mantenedor ni ejecución como root.
- [x] Librerías propias con RELRO parcial: compilar con RELRO completo, PIE y `-C control-flow-guard` en Windows. (comprobado el 2026-12-15 con `readelf` en el `friki` v0.1.2 de Linux x86_64: PIE, RELRO completo con `BIND_NOW` y pila no ejecutable; CFG en `.cargo/config.toml` para Windows)

### 14. Criterios de aceptación globales

- [x] `cargo audit` y `cargo deny` limpios en CI.

## Siguiente versión (trabajo del 2026-12-15, con agentes y revisado)

### Estado (2026-11-25)

- [x] Los scripts Rhai no contestan a consultas DSR/DA del remoto (las respuestas se descartan, acotadas a 4 KiB). (2026-12-15: `friki script` ya responde; la TUI ya lo hacía)

### 2. Núcleo SSH-2

- [x] **Claves de host y de usuario:** Ed25519, ECDSA (P-256/384/521), RSA con rsa-sha2-256/512; certificados OpenSSH. (2026-12-15: certificados de usuario con `-cert.pub`, `certificate_files` y del agente; probado con Ed25519 contra OpenSSH, RSA/ECDSA sin probar)
- [x] Jump hosts / ProxyJump y proxy HTTP/SOCKS. (2026-12-15: campo `proxy` y `--proxy`, HTTP CONNECT y SOCKS5 sin credenciales; con ProxyJump se aplica al primer salto)

### 3. Terminal

- [x] Emulaciones objetivo: xterm-256color, VT100/102/220, ANSI, Linux, SCO ANSI; después Wyse 50/60 y TVI si hay demanda. (2026-12-15: SCO ANSI con teclas de terminfo `scoansi`; colores y cursor propios de SCO ignorados, sin probar contra un SCO real)

### 8. Sesiones y configuración

- [x] Importar `~/.ssh/config` y `known_hosts`; exportar a OpenSSH. (2026-12-15: `sessions export-ssh-config` y `known-hosts import`; sin pasarlo por `ssh -G`)
- [x] Configuración con esquema versionado y migraciones. (2026-12-15: `version` con v1 implícita, error ante una versión futura y `migrate()` como único punto)

### 10. Pruebas

- [x] Servidores de prueba con algoritmos concretos: debe fallar al negociar uno débil. (2026-12-15: cinco sshd con una familia débil cada uno; todos fallan con `Error::Negotiation`)

### 14. Criterios de aceptación globales

- [x] Se conecta a un OpenSSH reciente y a uno antiguo (con `--features legacy`) con los algoritmos documentados. (2026-12-15: OpenSSH 9.2 ofreciendo solo algoritmos heredados, incluidos group1, 3DES-CBC y ssh-rsa; DSA sin probar porque OpenSSH ya no lo compila)

### 19. Paquetes RPM para Rocky Linux 9 y 10

- [x] `.rpm` del CLI y de la app en cada release, firmados y en `SHA256SUMS` como el resto. (2026-12-16, comprobado en local con contenedores aarch64 y en GitHub con el ensayo a mano de `release.yml` (ejecución 49753175882, `v0.1.3`): `build-rpm` x86_64 y aarch64 instalan con `dnf` y arrancan; la app sale como `FrikiTerm_0.1.3_x86_64.rpm`)
  - CLI: `packaging/rpm/friki.spec`, compilado en un contenedor de Rocky 9 (glibc 2.34) para que el mismo paquete valga en 9 y 10. Instalado con `dnf` en Rocky 9 y 10 limpios: arranca, y página man y completions quedan en su sitio. El job `build-rpm` repite la instalación en CI.
  - App: bundle `rpm` de Tauri en `ubuntu-24.04` (glibc 2.39, la de EL10), con `webkit2gtk4.1` (EPEL) y `dbus-libs` como dependencias. Instalado con `dnf` en Rocky 10 limpio con EPEL; `ldd` resuelve sus 130 bibliotecas. No se ha visto arrancar: Rocky 10 no trae Xvfb (ni AppStream, ni CRB, ni EPEL).
  - Sin app para Rocky 9: Tauri 2 necesita WebKitGTK 4.1 (libsoup 3) y EL9 solo trae la 4.0, ni en EPEL.

### 18. Descripción de las releases

- [x] Título y descripción identificativos. (2026-12-16: `scripts/release-notes.sh` saca la sección de la versión del CHANGELOG, con lema opcional para el título, y añade tabla de descargas y cómo verificar; `release.yml` lo usa en lugar de `--generate-notes` y lo muestra en el resumen del ensayo. Probado en local con v0.1.1 y v0.1.2, con y sin lema, y fallando sin sección o con versión inválida; aún no ejecutado en GitHub. La release v0.1.2 reescrita a mano con él, sin las filas de RPM que no tenía, y cotejados sus 14 ficheros con los publicados. La v0.1.0 sigue con el formato antiguo.)
- [x] Publicada v0.1.4 (2026-12-18 18:19 UTC, ejecución 50322913982) con título y notas del CHANGELOG: 36 ficheros (CLI en 5 plataformas, `.deb`, `.rpm` el9 x86_64/aarch64, app en dmg/msi/exe/AppImage/deb/rpm, APK), cada uno con su firma sigstore, y SHA256SUMS. Comprobado: suma del CLI macOS aarch64 correcta y `friki --version` = 0.1.4. La etiqueta `v0.1.3` (89d198e) quedó sin release.

### Trabajo del 2026-12-16 (agentes, revisado e integrado)

- [x] Reenvío de puertos local/remoto/dinámico (SOCKS), X11 y agente (opt-in). (Local, remoto, dinámico y agente ya estaban. X11 nuevo: opt-in y no confiable como `ssh -X`, cookie falsa al servidor y sustitución por la real de `xauth`, rechazo de canales no pedidos, tope de 64 canales; `-X` en la CLI y casilla en Desktop, oculta en Android. Probado con un servidor X falso contra el sshd de pruebas; sin probar con un servidor X real ni en Windows.)
- [x] Keepalive, reconexión y timeouts configurables. (Timeout e intervalo ya estaban. Nuevos `keepalive_max` y `reconnect_attempts` con espera de 1 a 30 s, en la TUI y en Desktop, y opciones `--connect-timeout`, `--keepalive`, `--keepalive-max`, `--reconnect` en la CLI. Probado que un servidor mudo se detecta por keepalive en ~3 s; la reconexión de punta a punta no tiene prueba.)
- [x] SNI y ALPN activados. (SNI ya lo enviaba rustls; ahora probado con servidor local. ALPN `ftp` en FTPS; Telnet sin ALPN por no haber identificador registrado.)
- [x] Revocación por CRL opcional (`tls_revocation`, modos `soft`/`strict`, PEM o DER) en Telnet/TLS y FTPS. Probada con CRL generadas en la prueba; OCSP sigue pendiente en TODO.md §9.
- Verificación de `main` tras integrar: fmt, clippy (también `legacy` y Android), deny, audit, 606 pruebas del workspace con integración SSH/Telnet (0 fallos), integración legacy, 56 de `src-tauri` con sshd, svelte-check, vitest, build web y e2e.

### CI/CD optimizado (2026-12-17)

- [x] Caché de Rust (`Swatinem/rust-cache`, guardada solo desde `main`) en CI, Desktop y fuzzing; la verificación de la release restaura la de CI. Ubuntu ya no ejecuta los tests dos veces. Cancelación de ejecuciones viejas por rama (no en `main`). Sin CI ni Desktop por cambios solo de `*.md`/`docs/` ni al subir etiquetas. Fuzzing en `fuzz.yml`, diario y a mano. Medido en GitHub con la caché llena: CI Ubuntu 473→271 s, Windows 481→232 s, macOS 358→151 s, `legacy` 316→165 s; Desktop macOS 448→158 s, Ubuntu 337→158 s; verificación de la release 223→107 s. Ensayo completo de la release en verde (ejecución 49929933857). Pendiente si se quiere: macOS Intel de la release (26 min) compilado en cruzado desde ARM, y auditoría de dependencias diaria.

### Revisión de TODO.md (2026-12-18)

- [x] Teclado: mapeo configurable, teclas de función, modos de aplicación, bracketed paste. (Comprobado en el código: `keymap` por sesión en `friki-core/src/config.rs`, tecla → bytes con escapes; `encode_key` en `friki-term` codifica F1–F12 por emulación y el cursor en modo aplicación; bracketed paste respetado al pegar y confirmación si el remoto no lo activó; atajos de la TUI en `config.toml`.)
- [x] Cola de transferencias: pausar, reanudar, reintentos, reconexión, paralelismo y límite de ancho de banda. (`friki-xfer/src/queue.rs`: `pause`, `cancel`, `parallel` 2, `retries` 3, `bandwidth`, reanudación `Auto`/`Never` sobre `.friki-part`; cola en Desktop. Ya contado en la fase 3; no hay opción «luego»: se reanuda o no.)
- [x] RDP: pruebas de integración contra `ironrdp-server` en CI. (`crates/friki-rdp/tests/servidor_falso.rs`, 6 pruebas: NLA con rectángulos y tecla (sin pérdida y RemoteFX), certificado rechazado y contraseña incorrecta, cambio de resolución, portapapeles; corren en `cargo test --workspace` de los tres sistemas. El banco de redes va aparte con `#[ignore]` y se salta en CI.)

### Agentes del 2026-12-19 (Haiku, revisados e integrados)

- [x] Gestor de sesiones: plantillas y herencia de opciones. (`template` e `is_template` en `SessionConfig`; herencia por mezcla de tablas TOML, en cadena hasta 8, con error claro ante ciclo o plantilla inexistente; al guardar solo se escribe lo que difiere; no se borra una plantilla en uso (añadido en la revisión). `sessions list` y Desktop. 6 pruebas en `friki-core`.)
- [x] Conjuntos de caracteres: campo `encoding` con `encoding_rs` (decodificador con estado, `?` para lo no representable), en el emulador de la TUI y en la terminal de Desktop; `--encoding` en la CLI. 7 pruebas en `friki-term/src/charset.rs`. Sin CP437 ni prueba contra un equipo real.
- [x] Scripting: `Application.Version`, `GetScriptTab()`, `FileTransfer`, `OpenSessionConfiguration().GetOption()` de solo lectura con permiso `config` denegado por defecto. 4 pruebas nuevas en `friki-script`.
- [x] Campo `tls_revocation` en el formulario de host de Desktop (Telnet/TLS), con validación «revocación sin CRL».
- [x] SFTP en Android con el directorio de la app (`download_dir()/FrikiTerm`). Clippy para Android limpio; sin probar en un dispositivo.
- [x] RDP por un bastión SSH (`rdp_via`): canal `direct-tcpip` del bastión, verificado como cualquier sesión SSH; huella RDP con el host real. Prueba `nla_por_bastion_ssh` contra el servidor RDP falso a través del sshd de pruebas.
- [x] Compresión `zlib@openssh.com`: **descartada** (decidido el 2026-12-19). La política de algoritmos la rechaza a propósito (`crates/friki-ssh/src/policy.rs`): añade superficie de ataque y la ganancia hoy es mínima.

### Agentes del 2026-12-19, segunda tanda (Haiku, revisados e integrados)

- [x] Ninguna opción de seguridad se degrada en silencio. (Inventario en `docs/SEGURIDAD-DEGRADACIONES.md`: 23 puntos, 4 sin rastro corregidos: clave de host cambiada aceptada una vez, Telnet sin TLS (solo Telnet; en RAW y TN3270 el aviso se mezclaría con los datos, ajustado en la revisión, con prueba), S3 sin TLS con `FRIKI_S3_INSECURE=1` y `friki script` con permisos ampliados. RDP no tiene canal de avisos: el rastro son sus diálogos de certificado.)
- [x] CP437 (`cp437`, `ibm437`, `437`): tabla propia de 128 entradas, comprobada contra el códec `cp437` de Python; en la TUI, Desktop y la CLI.
- [x] `Tab.Caption` en la TUI: nombre de la pestaña al lanzar el script (no sigue si se renombra después). `GlobalConfiguration` descartado mientras no haya ajustes globales que exponer.
- [x] SFTP en Android: dónde se guardan los ficheros, visible bajo la cabecera del panel local (antes solo en el `title`). Prueba e2e en el bloque Android.
- [x] Alcance de compatibilidad (decidido el 2026-12-19): importar de PuTTY (`.reg` y `~/.putty/sessions`) y SecureCRT (carpeta `Sessions`), en la CLI (`sessions import --from`) y en Desktop, sin contraseñas, sin pisar sesiones existentes (guardado común con `import-ssh-config`). Termius descartado: no documenta exportación de hosts. 19 pruebas de importación y prueba a mano con la CLI (`--dry-run`) de un `.reg` UTF-16 y una carpeta de SecureCRT.
- [x] Publicada v0.1.5 (2026-12-19 12:30 UTC, ejecución 50484494248): 36 ficheros con firma sigstore y SHA256SUMS. Comprobado: suma del CLI macOS aarch64 correcta y `friki --version` = 0.1.5.

## Versión 0.1.6 (2026-12-19)

- **Multi-idioma** (español e inglés) en todo el programa: Desktop, TUI, CLI (también la ayuda de clap) y mensajes de error de los crates. Idioma del sistema por defecto y configurable (Ajustes en Desktop, `language` en `config.toml`, `FRIKI_LANG`, `--lang`). Fase 1: crate `friki-i18n` y `docs/I18N.md`. Fase 2: unas 1.300 cadenas por idioma, traducidas por áreas con 7 agentes en paralelo e integradas. Comprobado: fmt, clippy (workspace, legacy, src-tauri y Android), deny, audit, 670 pruebas del workspace y 57 de src-tauri (con sshd y telnetd de Docker), pruebas legacy, paridad de claves es/en en Rust y en Desktop, pruebas en inglés por área, `npm run check`, vitest, build y 76 e2e; `friki --lang en --help` a mano. Sin probar: detección del idioma del sistema en Windows, Linux y Android.
- **Mejoras del multi-idioma** (2026-12-19): notificación de Android traducida desde Rust; pruebas de que las claves literales del código existen (Rust y Desktop, comprobado que fallan con una errata); idioma documentado en README (con presentación en inglés), INSTALL y DESKTOP; notas de release con aviso y resumen en inglés; selector de idioma en la TUI (prefijo + `l`, guarda en `config.toml`); revisión del inglés (76 cadenas, glosario unificado). Comprobado: verificación completa (673 pruebas del workspace y 57 de src-tauri, vitest, 76 e2e, clippy de Android) y el Kotlin compilado con Gradle. Sin probar: el selector de la TUI en una terminal real y la notificación en un dispositivo.
- **Importar `.rdp`, mRemoteNG y Remmina** (2026-12-19): `--from rdp|mremoteng|remmina` en la CLI y en «Importar de…» de Desktop, con avisos para lo no traducible y sin contraseñas. Nombres de campos contrastados con fuentes públicas: «Supported RDP properties» de Microsoft (allí se corrigió `audiomode`: solo 0 es redirección), el serializador XML de mRemoteNG y `remmina_file.c`/plugins SSH y RDP de Remmina. Fixtures inventados; sin probar con exportaciones reales.

- [x] Publicada v0.1.6 (2026-12-19 18:09 UTC, ejecución 50506765427): 36 ficheros con firma sigstore y SHA256SUMS; las notas llevan el aviso en inglés y el APK. Comprobado: suma del CLI macOS aarch64 correcta y `friki --version` = 0.1.6.

## Versión 0.1.7 (2026-12-27)

- **SFTP en Desktop**: subir y descargar con botones, clic derecho y arrastre; velocidad; enlaces simbólicos (probados contra el `sftp-server` de OpenSSH, con uno roto y uno en bucle); recargar.
- **Contraseñas**: campo en el formulario (SSH y RDP), en el llavero; `keyboard-interactive` que solo pide la contraseña se trata como `password`; la reconexión vuelve a mirar el llavero; aviso si no se puede guardar.
- **Botones** editables desde la terminal. **Menú de Hosts**: sus acciones no hacían nada; corregido, con prueba.
- **RDP**: sonido y carpeta compartida, apagados por defecto y probados solo contra `ironrdp-server`.

- [x] Publicada v0.1.7 (2026-12-27 13:55 UTC, ejecución 52104393784): 36 ficheros; sumas y procedencia verificadas, CLI y app de macOS ARM arrancadas.

## SFTP más rápido (2026-12-27, sin publicar)

- `TCP_NODELAY` en la conexión SSH (directa y por proxy), 64 escrituras y 8 lecturas en vuelo por fichero (2 MB, como la ventana SSH), plazo por petición de 10 a 60 s, y hasta 8 ficheros de una carpeta a la vez (`RemoteFs::parallel_files`; solo SFTP; los de más de 1 MB, de uno en uno). Desktop y la CLI llevan la cuenta por fichero.
- **Medido** contra el sshd de OpenSSH del Mac con 20 ms de ida y vuelta simulados (antes → ahora; `sftp` del sistema): subir 100 MB 11,6 → 3,1 s (2,4); bajar 100 MB 2,4 → 2,5 s (2,9); subir 200 ficheros de 4 KB 45,7 → 4,4 s (15,7); bajarlos 21,1 → 3,2 s (21,2). Contenido idéntico en todas. Los tiempos de `sftp` incluyen conectar (0,6 s).
- Con la línea a 250 KB/s, bajar 5 MB daba un `Timeout` y un reintento (30,2 s); ahora ninguno (20,5 s).

## Parámetros generales de SSH y SFTP en Ajustes (2026-12-27, sin publicar)

- `desktop.toml`: `sshTimeout`, `sshKeepalive`, `sshKeepaliveMax`, `sshReconnect`, `sftpJobs`, `sftpFiles`, `sftpRetries` y `sftpLimit` (KB/s). Se aplican en terminal, SFTP y bastión RDP (`DesktopSettings::apply_ssh`), y al crear cada cola (`queue_options`). La CLI y la TUI no los leen.
- Límite conocido: los TOML de sesión siempre escriben el plazo y el keepalive, así que un host puesto a mano al valor de fábrica (15 s, 30 s) también toma el general.

## Herramientas de host (2026-12-27, sin publicar)

- Diseño en `docs/disenos/2026-12-27-herramientas-de-host.md`. Menú del host: comprobar (`host_check`, TCP con 5 s), encender por red (`host_wake`, campo `mac` de la sesión), copiar dirección y comando `ssh`, instalar clave.
- **Ficha** (`HostInfoView`, `host_info`): `cmd/host_info.sh` por la entrada estándar de `sh -s`, solo lectura y sin `sudo`; conexión propia (`conn_open` con `tool`), sin redirecciones ni contar como reciente. No llama a Podman si el usuario no tiene almacén, porque `podman ps` lo crearía.
- **Acciones**: el comando se escribe en una pestaña nueva cuando el servidor lleva 300 ms callado (`whenQuiet`); si en 10 s no ocurre, no se escribe y se ofrece copiarlo. Lo que cambia algo se confirma antes. En Proxmox se actualiza con `apt full-upgrade`.
- «Comandos típicos» en Snippets (`snippet-presets.ts`) y SFTP en la carpeta personal (`RemoteFs::home`).
- **Comprobado**: la consulta en contenedores de Alpine 3.25, Debian 13, Rocky 10.3 y Ubuntu 24.04 con systemd (un servicio fallido a propósito), y por SSH contra `docker/sshd-test` (Debian 12), igual que el SFTP; el resto, con pruebas y el backend simulado. **Sin comprobar**: encender un equipo real, Proxmox, Podman y las acciones en la app real.

## Buscar equipos en la red (2026-12-27, sin publicar)

- [x] **«Buscar en la red» en el formulario del host** (Desktop, no en Android): red y puertos editables, resultados según llegan, filtro, parar, y aviso de los ya guardados. Diseño en `docs/disenos/2026-12-27-buscar-en-la-lan.md`. Dependencias nuevas: `if-addrs` y `dns-lookup`. Comprobado: 5 pruebas en Rust con servidores locales (SSH, RDP y un puerto que no es SSH), el saludo de un OpenSSH 9.2 real leído aparte, unidad y navegador; las dos librerías compilan para Android y Windows. **Sin recorrer ninguna red real.**

## Repaso de seguridad de la 0.1.8 (2026-12-27)

- [x] **Dependencias**: actualizadas las compatibles con Rust 1.89 y con al menos 7 días publicadas; `cargo deny`, `cargo audit` y `npm audit` limpios (`zbus`, exceptuada). También las de `fuzz`. `gitleaks` sin hallazgos en los commits de la rama.
- [x] **Revisión del código nuevo**: cinco hallazgos, corregidos con su prueba. (1) Dos ficheros cuyo nombre es el mismo en disco (`a` y `A` en macOS y Windows, o `x` y `x.friki-part`) podían copiarse a la vez y mezclarse: ahora cada destino se reserva. (2) La ficha del host aceptaba salida sin límite: tope de 1 MB. (3) `sudo`/`doas` se tomaba del servidor sin validar. (4) Filas repetidas rompían la ficha. (5) Caracteres de control en la dirección, el usuario o el salto de un perfil: se rechazan al guardar y se quitan al copiar.

## La 0.1.8 no se publicó; sale como 0.1.9 (2026-12-27)

- [x] La etiqueta `v0.1.8` existe pero no tiene release: el instalador de Windows no compilaba. Al actualizar, `cpal` pasó de `windows` 0.62 a 0.61 y `ironrdp-rdpsnd-native` 0.9.0 dejó de recibir una función (`IMMDevice::Activate`) que no pide en su manifiesto. Arreglo: en `apps/desktop/src-tauri/Cargo.lock`, `cpal` usa `windows` 0.62.2. **Ojo con `cargo update`**: puede volver a bajarlo. La CI compila ahora el escritorio en Windows (`desktop.yml`). Las etiquetas `v*` no se pueden mover ni borrar: antes de crear una, lanzar el ensayo (`release.yml` a mano).

## Mantenimiento tras la 0.1.9 (2026-12-28, rama `mantenimiento-0.1.10`)

- [x] **Tauri 2.13.1** (JS y Rust), `ironrdp-tls` 0.3.2 e `ironrdp-mstsgu` 0.1.2. El `rust-version` del escritorio pasa a 1.94, que es lo que ya exigía `friki-rdp`; el resto del proyecto sigue en 1.89.
- [x] **Alerta de `glib`** (GHSA-wrw7-89jp-8q8g): Tauri 2.13 trae `glib` 0.22.11. Fuera seis excepciones de `deny.toml` cuyos crates ya no están.
- [x] **Prueba RDP intermitente**: era la prueba. El servidor falso mandaba el rectángulo a los 300 ms y, con el equipo cargado, el cliente aún no había pintado la pantalla inicial y juntaba los dos cambios. Ahora espera a que el cliente pinte. Con 90 copias a la vez: antes fallaban 86; ahora, ninguna.
- Comprobado: clippy, 78 pruebas y 106 de interfaz en el Mac; clippy y pruebas en Ubuntu 24.04 (arm64); clippy de Android; `cargo deny`; la app de macOS arranca y pinta. En Ubuntu, un primer intento falló al enlazar las pruebas con información de depuración y sin ella pasó; causa sin confirmar. Windows, sin comprobar: lo hace la CI.

## Cliente FTP (2026-12-28, rama `ftp-escritorio`)

- [x] **FTP y FTPS en la aplicación**, sobre el panel de ficheros. Diseño y decisiones en `docs/disenos/2026-12-28-cliente-ftp.md`.
- Comprobado con vsftpd, ProFTPD y Pure-FTPd en Docker, en pasivo (Mac y Linux) y en activo (Linux): subir y bajar 63 ficheros, reanudar, renombrar y borrar; en vsftpd, también acceso anónimo y corte por inactividad. IPv6, con pyftpdlib. Pruebas y clippy en el Mac, clippy de Android y 108 de interfaz.
- Sin comprobar: equipos de verdad, Windows y la app de Android en un teléfono.
- [x] **Nombres que no están en UTF-8 y FTP en «Buscar en la red»** (2026-12-29). Comprobado: ida y vuelta en Latin-1 contra vsftpd, las otras siete pruebas con servidores reales, workspace, escritorio, interfaz y e2e. Sin comprobar: un servidor antiguo de verdad y la búsqueda en una red real.
