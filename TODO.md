# FrikiTerm: TODO

Cliente SSH/terminal y transferencia de archivos en Rust, inspirado en las capacidades de clientes como SecureCRT/SecureFX y Termius.

## Estado (2026-11-25)

**Fases 1 a 5 hechas.** 392 pruebas (más 51 con la feature `legacy`), incluidas las de integración contra OpenSSH y telnetd reales en Docker; `cargo deny` y `cargo audit -D warnings` limpios; CI en Linux, macOS, Windows, MSRV 1.89 y `legacy`. Cuatro pasadas de revisión (corrección con Opus y seguridad con Fable, tras la fase 1 y al final), con todos los hallazgos altos y medios corregidos.

Detalle de cada fase en `DONE.md`.

**Pendiente:**
- [ ] Probar a mano la TUI en Linux y Windows (en macOS probada a mano el 2026-11-25: funciona).
- [ ] Sin probar en real: puerto serie con hardware (la prueba con par PTY corre en el CI de Linux), FTP contra un servidor real, interoperabilidad Zmodem con `rz/sz` fuera del contenedor. (ConPTY sí se prueba en el CI de Windows.)
- [ ] Sin probar en real (fase 6): agente de Windows y reenvío (solo compila en el CI de Windows), PKCS#11 con un token y login SSH real, GSSAPI contra un KDC, TN3270 contra un host, S3 en la CI (MinIO solo en local), Kermit con C-Kermit solo en local.
- [ ] Los scripts Rhai no contestan a consultas DSR/DA del remoto (las respuestas se descartan, acotadas a 4 KiB).
- [ ] Revisar las excepciones de `deny.toml` / `.cargo/audit.toml` antes del 2027-05-25.

## 0. Reglas del proyecto

- [ ] **Sala limpia.** Se implementa desde RFC y documentación pública. No se copia ni se traduce código de ningún producto; solo se toma como referencia qué hace, a partir de su documentación pública. No hay nada de licencias, ofuscación ni credenciales ajenas.
- [ ] **Reutilizar antes que escribir.** Ninguna criptografía ni parser de protocolo propios si hay crate mantenido (ver sección 12).
- [ ] **Seguro por defecto.** Los puntos débiles conocidos de los clientes de referencia son requisitos negativos (sección 11).

## 1. Decisiones abiertas (resolver antes de la fase 2)

- [ ] **Alcance de compatibilidad:** ¿importar sesiones de SecureCRT/OpenSSH? ¿qué se considera "compatible"?

## 2. Núcleo SSH-2

- [ ] **Claves de host y de usuario:** Ed25519, ECDSA (P-256/384/521), RSA con rsa-sha2-256/512; certificados OpenSSH.
- [ ] Compresión `zlib@openssh.com` opcional, desactivada por defecto.
- [ ] Reenvío de puertos local/remoto/dinámico (SOCKS), X11 y agente (opt-in).
- [ ] Keepalive, reconexión y timeouts configurables.
- [ ] Jump hosts / ProxyJump y proxy HTTP/SOCKS.

## 3. Terminal

- [ ] Emulaciones objetivo: xterm-256color, VT100/102/220, ANSI, Linux, SCO ANSI; después Wyse 50/60 y TVI si hay demanda.
- [ ] Teclado: mapeo configurable, teclas de función, modos de aplicación, bracketed paste.
- [ ] Colores, fuentes, conjuntos de caracteres y UTF-8 correcto.

## 5. Transferencia de archivos

- [ ] Cola de transferencias: pausar, reanudar (ahora/luego/nunca), reintentos, reconexión, paralelismo y límite de ancho de banda.

## 7. Scripting

- [ ] Lenguaje decidido (sección 1) y API pública mínima equivalente: `Application`, `Session`, `Screen`, `Tab`, `FileTransfer`, `Dialog`, `GlobalConfiguration`, `SessionConfiguration`.

## 8. Sesiones y configuración

- [ ] Gestor de sesiones (carpetas, plantillas, herencia de opciones).
- [ ] Importar `~/.ssh/config` y `known_hosts`; exportar a OpenSSH.
- [ ] Configuración con esquema versionado y migraciones.

## 9. TLS

- [ ] SNI y ALPN activados.
- [ ] Revocación (OCSP/CRL) opcional y configurable.

## 10. Pruebas

- [ ] Servidores de prueba con algoritmos concretos: debe fallar al negociar uno débil.

## 11. Requisitos negativos: lo que el producto de referencia hace peor o no documenta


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
- [ ] Cada requisito de este fichero enlaza a su prueba o a su issue.

## 16. Android (v0.1.2, añadido 2026-12-14)

Alcance: cliente SSH/SFTP con OTP sobre Tauri v2. Sin terminal local ni puerto serie en esta versión.

- [ ] **SFTP en Android** (fuera de la beta 0.1.2, que es solo SSH): el panel local usa `home()`, que en Android no existe, y elegir carpeta devuelve `None`. Diseñar descargas/subidas con el directorio de la app y el selector o compartir del sistema.
- [ ] **Release** (APK en GitHub Releases como beta solo SSH, decidido 2026-12-14): hecho en el repo: job `build-android` en `release.yml` (APK `aarch64` de release, NDK 28.2, JDK 17, firmado con `keystore.properties` leído por `gen/android/app/build.gradle.kts`, entrada `FrikiTerm_<versión>_android-aarch64.apk` en SHA256SUMS, cosign y atestación) y sección Android en `docs/INSTALL.md`. Falta, acción del dueño: crear el keystore y los 4 secretos `ANDROID_*` en el entorno `release` (pasos en `docs/INSTALL.md`), y comprobar el job en una release real. Beta solo SSH; Play Store, más adelante.

## 17. RDP contra Windows (siguiente versión, añadido 2026-12-15)

Base: `ironrdp` 0.18 (Devolutions, MIT OR Apache-2.0, MSRV 1.89). Solo en Desktop: la TUI y la CLI no muestran gráficos. Prueba previa: compila con la toolchain fijada; `cargo deny` limpio salvo dos crates sin mantenimiento que trae `sspi` (`pin-utils`, RUSTSEC-2026-0441; `atomic-polyfill`, RUSTSEC-2023-0089).

- [ ] **Prototipo (MVP)** en una rama, tras la feature `rdp`: NLA (NTLM), huella del certificado TLS guardada la primera vez y aviso si cambia (como `known_hosts`), escritorio en un `<canvas>` con rectángulos parciales enviados desde Rust, teclado y ratón, tamaño ajustado a la ventana y portapapeles de texto. Seguro por defecto: NLA obligatoria, sin la seguridad RDP antigua (RC4).
- [ ] **Rendimiento configurable** por host: perfiles (bajo, medio, alto) y un modo **automático** que ajusta la calidad según la conexión medida (RTT, ancho de banda, tiempo de decodificado y pintado). Lo que se negocia al conectar (profundidad de color, códecs) solo cambia al reconectar; el resto (fotogramas por segundo, agrupado de rectángulos), en caliente.
- [ ] Llegar por un bastión: RDP a través de ProxyJump o `-L` sin exponer el 3389.
- [ ] Pruebas de integración contra `ironrdp-server` en CI; prueba a mano contra Windows 11 y Windows Server en una máquina virtual.
- [ ] Después del MVP: audio, unidades compartidas, Kerberos, RD Gateway, importar `.rdp` y Android (ratón táctil y teclado).
