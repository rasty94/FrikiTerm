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

- [ ] Importar de PuTTY, SecureCRT, `.rdp`, mRemoteNG y Remmina: probar con exportaciones reales (en particular `ProxyMethod` de PuTTY y las claves `Identity Filename V2` / `Password V2` de SecureCRT). Telnet/SSL y serie de SecureCRT, sin mapear.

## 3. Terminal

- [ ] Probar los juegos de caracteres contra un equipo real (Latin-1, Shift_JIS, CP437, consola serie).

## 7. Scripting


## 9. TLS

- [ ] Revocación por OCSP: **aplazada** (decidido el 2026-12-19) mientras la CRL baste. rustls/webpki no valida la respuesta grapada y consultarla en línea exige un cliente HTTP y un parser OCSP propios. Reabrir si un usuario la necesita.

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

- [ ] Cada requisito de este fichero enlaza a su prueba o a su issue.

## 16. Android (v0.1.2, añadido 2026-12-14)

Alcance: cliente SSH/SFTP con OTP sobre Tauri v2. Sin terminal local ni puerto serie en esta versión.

- [ ] **SFTP en Android**: probarlo en un dispositivo o emulador. Elegir cualquier carpeta (SAF, `content://`) y compartir del sistema, a futuro.

## 17. RDP contra Windows (siguiente versión, añadido 2026-12-15)

Base: `ironrdp` 0.18 (Devolutions, MIT OR Apache-2.0, MSRV 1.89). Solo en Desktop: la TUI y la CLI no muestran gráficos. Prueba previa: compila con la toolchain fijada; `cargo deny` limpio salvo dos crates sin mantenimiento que trae `sspi` (`pin-utils`, RUSTSEC-2026-0441; `atomic-polyfill`, RUSTSEC-2023-0089).

- [ ] **Prototipo (MVP)**: hecho e integrado el 2026-12-15 (`crates/friki-rdp`, vista en Desktop) y probado contra `ironrdp-server` (NLA, rectángulos sin pérdida y RemoteFX, teclado, huella). Tamaño de la ventana (`displaycontrol`) y portapapeles de texto (`cliprdr`) hechos el 2026-12-15, probados contra `ironrdp-server` (sin arrancar la app: falta ver si la WebView pide permiso al leer el portapapeles). Cursor remoto hecho el mismo día (probado contra `ironrdp-server`; la posición que manda el servidor se ignora porque la WebView no mueve el puntero). Conexión rápida (`rdp://`) hecha el mismo día. **Falta**: probarlo contra Windows. Plan original: en una rama, tras la feature `rdp`: NLA (NTLM), huella del certificado TLS guardada la primera vez y aviso si cambia (como `known_hosts`), escritorio en un `<canvas>` con rectángulos parciales enviados desde Rust, teclado y ratón, tamaño ajustado a la ventana y portapapeles de texto. Seguro por defecto: NLA obligatoria, sin la seguridad RDP antigua (RC4).
- [ ] **Rendimiento configurable** (hecho el 2026-12-15: `rdp_quality` y gobernador con histéresis, 3 muestras para bajar y 10 para subir; calibrado el 2026-12-15 con siete redes simuladas, sin cambiar umbrales: `docs/RDP-CALIDAD.md`. **Falta**: una medida de latencia mejor, porque la actual («pulsación → siguiente cambio de pantalla») se queda corta en redes lentas y el modo automático tarda 24–39 s en bajar la calidad; probar un `RefreshRectangle` de 1×1 iniciado por el cliente contra Windows. Y calibrar con redes reales usando `FRIKI_RDP_STATS`) por host: perfiles (bajo, medio, alto) y un modo **automático** que ajusta la calidad según la conexión medida (RTT, ancho de banda, tiempo de decodificado y pintado). Lo que se negocia al conectar (profundidad de color, códecs) solo cambia al reconectar; el resto (fotogramas por segundo, agrupado de rectángulos), en caliente.
- [ ] Prueba a mano contra Windows 11 y Windows Server en una máquina virtual. Aplazada (2026-12-19): sin máquina virtual con Windows por ahora.
- [ ] Audio y carpeta compartida: hechos en la v0.1.7 (2026-12-27), probados solo contra `ironrdp-server`. **Falta**: oírlo de verdad y probar ambos contra Windows.
- [ ] Después del MVP: Kerberos, RD Gateway, importar `.rdp` y Android (ratón táctil y teclado).

## 20. Versión 0.1.6 (añadido 2026-12-19)

- [ ] **Importar desde Termius**: **aplazado** (decidido el 2026-12-19). Termius no documenta exportación. Sus datos están en IndexedDB de Chromium (`Termius/IndexedDB/file__0.indexeddb.leveldb`, LevelDB con comparador propio `idb_cmp1`, valores con serialización de V8), cifrados campo a campo con secretbox de NaCl (XSalsa20-Poly1305, cabecera `0x04 0x01` y nonce de 24 bytes) con la `localKey` del llavero (macOS: servicio `Termius` o `Termius (MAS)`; Windows: `Termius/localKey`; Linux snap: `termius-app`), y el esquema cambia entre versiones. Estimado en más de 1.200 líneas y 2–3 dependencias (una de ellas prerelease), y solo validable con datos reales. Fuentes (no oficiales): github.com/y01and3/termius-export, github.com/LXiuu/termius-data-exporter, github.com/mh03r932/termius-to-sshconfig.

## 21. Después de la 0.1.7 (añadido 2026-12-27)

- [ ] **Buscar en la red, en una red real** (hecho el 2026-12-27, ver `docs/disenos/2026-12-27-buscar-en-la-lan.md`): probado solo con servidores locales; falta en la app, con el permiso de red local de macOS, y en Windows y Linux.
- [ ] **RUSTSEC-2026-0724** (`zbus`): exceptuada el 2026-12-27 en `deny.toml` del escritorio y en `.cargo/audit.toml`, porque no se compila en ninguna plataforma. Quitar la excepción cuando `tauri-plugin-opener` use `zbus` 6.
- [ ] **Actualizaciones que se dejaron fuera de la 0.1.8** (2026-12-27): `flate2` 1.2 (trae `sirocco`, con una versión del mismo día), `ironrdp-tls` 0.3.2 e `ironrdp-mstsgu` 0.1.2 (piden Rust 1.94; el mínimo es 1.89), Tauri 2.13 (JS y Rust a la vez), TypeScript 7 y Playwright 1.66.
- [ ] **Svelte 5.62 marca como en desuso** `class:`, `{@const}` y `use:`: 50 avisos de `svelte-check`, sin errores. `npx sv migrate const` arregla parte.
- [ ] **Reordenar pestañas arrastrando**: `TabBar.svelte` usa el arrastre HTML5, que Tauri captura en la app; en SFTP hubo que pasarlo a eventos de puntero. Comprobarlo en la app.
- [ ] **Herramientas de host en servidores reales** (hechas el 2026-12-27, ver `docs/disenos/2026-12-27-herramientas-de-host.md`): encender por red un equipo de verdad; la ficha en Proxmox y con Podman; las acciones escritas en la app real.
- [ ] **Prueba RDP intermitente** (visto el 2026-12-27): `nla_rectangulo_y_tecla_remotefx` (`crates/friki-rdp/tests/servidor_falso.rs`) falla a menudo con «se reenvió demasiado: 307200 px». Ya pasaba en la 0.1.7 (13 de 25 ejecuciones del binario de pruebas en el Mac). Hipótesis sin comprobar: la pantalla inicial y el rectángulo rojo se juntan en un lote.
- [ ] **Velocidad del SFTP en un servidor real**: lo medido es contra OpenSSH local con latencia simulada.
