# FrikiTerm: TODO

Cliente SSH/terminal y transferencia de archivos en Rust, inspirado en las capacidades de clientes como SecureCRT/SecureFX y Termius.

## Estado (2026-11-25)

**Fases 1 a 5 hechas.** 392 pruebas (más 51 con la feature `legacy`), incluidas las de integración contra OpenSSH y telnetd reales en Docker; `cargo deny` y `cargo audit -D warnings` limpios; CI en Linux, macOS, Windows, MSRV 1.89 y `legacy`. Cuatro pasadas de revisión (corrección con Opus y seguridad con Fable, tras la fase 1 y al final), con todos los hallazgos altos y medios corregidos.

Detalle de cada fase en `DONE.md`.

**Pendiente:**
- [ ] Probar a mano la TUI en Linux y Windows (en macOS probada a mano el 2026-11-25: funciona).
- [ ] Sin probar en real: puerto serie con hardware (la prueba con par PTY corre en el CI de Linux), FTP contra un servidor real, interoperabilidad Zmodem con `rz/sz` fuera del contenedor. (ConPTY sí se prueba en el CI de Windows.)
- [ ] Sin probar en real (fase 6): agente de Windows y reenvío (solo compila en el CI de Windows), PKCS#11 con un token y login SSH real, GSSAPI contra un KDC, TN3270 contra un host, S3 en la CI (MinIO solo en local), Kermit con C-Kermit solo en local.
- [ ] Revisar las excepciones de `deny.toml` / `.cargo/audit.toml` antes del 2027-05-25.

## 0. Reglas del proyecto

- [ ] **Sala limpia.** Se implementa desde RFC y documentación pública. No se copia ni se traduce código de ningún producto; solo se toma como referencia qué hace, a partir de su documentación pública. No hay nada de licencias, ofuscación ni credenciales ajenas.
- [ ] **Reutilizar antes que escribir.** Ninguna criptografía ni parser de protocolo propios si hay crate mantenido (ver sección 12).
- [ ] **Seguro por defecto.** Los puntos débiles conocidos de los clientes de referencia son requisitos negativos (sección 11).

## 1. Decisiones abiertas (resolver antes de la fase 2)

- [ ] **Alcance de compatibilidad:** ¿importar sesiones de SecureCRT/OpenSSH? ¿qué se considera "compatible"?

## 2. Núcleo SSH-2

- [ ] Compresión `zlib@openssh.com` opcional, desactivada por defecto.
- [ ] Reenvío de puertos local/remoto/dinámico (SOCKS), X11 y agente (opt-in).
- [ ] Keepalive, reconexión y timeouts configurables.

## 3. Terminal

- [ ] Teclado: mapeo configurable, teclas de función, modos de aplicación, bracketed paste.
- [ ] Colores, fuentes, conjuntos de caracteres y UTF-8 correcto.

## 5. Transferencia de archivos

- [ ] Cola de transferencias: pausar, reanudar (ahora/luego/nunca), reintentos, reconexión, paralelismo y límite de ancho de banda.

## 7. Scripting

- [ ] Lenguaje decidido (sección 1) y API pública mínima equivalente: `Application`, `Session`, `Screen`, `Tab`, `FileTransfer`, `Dialog`, `GlobalConfiguration`, `SessionConfiguration`.

## 8. Sesiones y configuración

- [ ] Gestor de sesiones (carpetas, plantillas, herencia de opciones).

## 9. TLS

- [ ] SNI y ALPN activados.
- [ ] Revocación (OCSP/CRL) opcional y configurable.

## 10. Pruebas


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

- [ ] Ninguna opción de seguridad se degrada en silencio; toda excepción queda en el log.
- [ ] Cada requisito de este fichero enlaza a su prueba o a su issue.

## 16. Android (v0.1.2, añadido 2026-12-14)

Alcance: cliente SSH/SFTP con OTP sobre Tauri v2. Sin terminal local ni puerto serie en esta versión.

- [ ] **SFTP en Android** (fuera de la beta 0.1.2, que es solo SSH): el panel local usa `home()`, que en Android no existe, y elegir carpeta devuelve `None`. Diseñar descargas/subidas con el directorio de la app y el selector o compartir del sistema.

## 17. RDP contra Windows (siguiente versión, añadido 2026-12-15)

Base: `ironrdp` 0.18 (Devolutions, MIT OR Apache-2.0, MSRV 1.89). Solo en Desktop: la TUI y la CLI no muestran gráficos. Prueba previa: compila con la toolchain fijada; `cargo deny` limpio salvo dos crates sin mantenimiento que trae `sspi` (`pin-utils`, RUSTSEC-2026-0441; `atomic-polyfill`, RUSTSEC-2023-0089).

- [ ] **Prototipo (MVP)**: hecho e integrado el 2026-12-15 (`crates/friki-rdp`, vista en Desktop) y probado contra `ironrdp-server` (NLA, rectángulos sin pérdida y RemoteFX, teclado, huella). Tamaño de la ventana (`displaycontrol`) y portapapeles de texto (`cliprdr`) hechos el 2026-12-15, probados contra `ironrdp-server` (sin arrancar la app: falta ver si la WebView pide permiso al leer el portapapeles). Cursor remoto hecho el mismo día (probado contra `ironrdp-server`; la posición que manda el servidor se ignora porque la WebView no mueve el puntero). Conexión rápida (`rdp://`) hecha el mismo día. **Falta**: probarlo contra Windows. Plan original: en una rama, tras la feature `rdp`: NLA (NTLM), huella del certificado TLS guardada la primera vez y aviso si cambia (como `known_hosts`), escritorio en un `<canvas>` con rectángulos parciales enviados desde Rust, teclado y ratón, tamaño ajustado a la ventana y portapapeles de texto. Seguro por defecto: NLA obligatoria, sin la seguridad RDP antigua (RC4).
- [ ] **Rendimiento configurable** (hecho el 2026-12-15: `rdp_quality` y gobernador con histéresis, 3 muestras para bajar y 10 para subir; calibrado el 2026-12-15 con siete redes simuladas, sin cambiar umbrales: `docs/RDP-CALIDAD.md`. **Falta**: una medida de latencia mejor, porque la actual («pulsación → siguiente cambio de pantalla») se queda corta en redes lentas y el modo automático tarda 24–39 s en bajar la calidad; probar un `RefreshRectangle` de 1×1 iniciado por el cliente contra Windows. Y calibrar con redes reales usando `FRIKI_RDP_STATS`) por host: perfiles (bajo, medio, alto) y un modo **automático** que ajusta la calidad según la conexión medida (RTT, ancho de banda, tiempo de decodificado y pintado). Lo que se negocia al conectar (profundidad de color, códecs) solo cambia al reconectar; el resto (fotogramas por segundo, agrupado de rectángulos), en caliente.
- [ ] Llegar por un bastión: RDP a través de ProxyJump o `-L` sin exponer el 3389.
- [ ] Pruebas de integración contra `ironrdp-server` en CI; prueba a mano contra Windows 11 y Windows Server en una máquina virtual.
- [ ] Después del MVP: audio, unidades compartidas, Kerberos, RD Gateway, importar `.rdp` y Android (ratón táctil y teclado).

## 18. Descripción de las releases (para v0.1.3, añadido 2026-12-15)

- [ ] Hoy `release.yml` crea la release con `--title "friki ${TAG}" --generate-notes`: como no hay PR (commits directos a `main`), el cuerpo de v0.1.2 quedó en una sola línea («Full Changelog: v0.1.0...v0.1.2») y el título no dice qué trae. Revisarlo al preparar v0.1.3.

## 19. Paquetes RPM para Rocky Linux 9 y 10 (añadido 2026-12-15)

- [ ] Publicar en cada release `.rpm` de `friki` (CLI) y de la app de escritorio para Rocky Linux 9 y 10 como mínimo (x86_64; aarch64 si sale barato), firmados con cosign y en `SHA256SUMS` como el resto.
  - Hoy Linux solo tiene `.tar.gz` y `.deb` del CLI (`cargo deb`) y `.deb`/AppImage de la app (`bundles: deb,appimage` en `ubuntu-latest`).
  - Compilar dentro de un contenedor de cada versión (o de la 9 para ambas): lo hecho en `ubuntu-latest` enlaza contra una glibc más nueva que la de EL9 y no arrancaría allí. Comprobar con `objdump -T` la glibc máxima que pide el binario.
  - App: Tauri tiene bundle `rpm`; comprobar qué paquete da `webkit2gtk-4.1` en EL9/EL10 (¿EPEL?) y declararlo en las dependencias del RPM. CLI: `cargo generate-rpm` u otra herramienta, a decidir.
  - Probar la instalación con `dnf install ./paquete.rpm` en contenedores limpios de Rocky 9 y 10 y arrancar `friki --version`; la app, al menos que resuelva sus bibliotecas (`ldd`).
