# Degradaciones de seguridad y su rastro

Criterio: ninguna opción de seguridad se degrada en silencio. Cuando el programa acepta algo
menos seguro de lo normal, por configuración del usuario o por un fallback, queda un aviso
visible (al usuario y/o en la salida de error) o una línea en el log.

El proyecto no usa `tracing` ni `log`. Su mecanismo es doble: `Connection::warnings()` (lista de
avisos de la conexión, que la CLI imprime con `eprintln!`, la TUI muestra al abrir la sesión y la
app de escritorio pasa a la interfaz) y `eprintln!` directo en la CLI.

Estado: **OK** = queda rastro (dónde); **FALTA** = no quedaba y se corrige; **N/A** = no relaja nada.

| Punto | Dónde está | Rastro que deja | Estado |
|---|---|---|---|
| Algoritmos SSH legacy (3DES, CBC, SHA-1, DSA) | `crates/friki-ssh/src/policy.rs` (`AlgorithmPolicy::legacy`), `crates/friki-ssh/src/session.rs` (`connect`) | Aviso en `warnings` al conectar; si se compiló sin la feature `legacy`, aviso de que solo se ofrecen algoritmos seguros. Indicador permanente en la TUI (`friki-tui/src/render.rs`) | OK |
| `require_strict_kex` desactivado (por defecto) | `crates/friki-ssh/src/session.rs` (`note_kex`, `kex_done`) | Aviso Terrapin en `kex_warnings`, que pasa a `warnings`. Con `require_strict_kex` activo, la conexión se aborta | OK |
| Clave de host desconocida aceptada | `crates/friki-ssh/src/verifier.rs` (`decide`) | Diálogo de confirmación (decisión explícita del usuario). No queda línea en `warnings` | OK (diálogo) |
| Clave de host **cambiada** aceptada una vez | `crates/friki-ssh/src/verifier.rs` (`verify`) | Diálogo con aviso de posible ataque. Antes no había línea en `warnings`; **corregido**: aviso «clave de host ... CAMBIADA: aceptada solo esta vez, no guardada» | FALTA → OK |
| Clave aceptada pero no guardada (error al escribir known_hosts) | `crates/friki-ssh/src/verifier.rs` (`verify`) | Aviso «no se pudo guardar la clave de host» en `warnings` | OK |
| known_hosts ilegible | `crates/friki-ssh/src/verifier.rs` (`verify`) | Rechaza la conexión (no relaja) | N/A |
| Reenvío del agente (`forward_agent`) | `crates/friki-ssh/src/session.rs` (`connect`) | Aviso en `warnings` (CLI, TUI y escritorio) | OK |
| Reenvío X11 (`forward_x11`; `x11_untrusted` lo restringe) | `crates/friki-ssh/src/session.rs` (`connect`) | Aviso en `warnings` (CLI, TUI y escritorio) | OK |
| Proxy HTTP CONNECT / SOCKS5 | `crates/friki-ssh/src/proxy.rs` | El túnel SSH sigue cifrado extremo a extremo; el proxy solo ve el destino. No relaja el canal | N/A |
| Revocación TLS en modo `soft` (`allow_unknown_revocation_status`) | `crates/friki-core/src/tls.rs` (`Soft`, `Degraded`) | `SOFT_NOTICE` como línea en la sesión Telnet (`friki-telnet/src/lib.rs`) y `eprintln!` en FTP (`friki-xfer/src/ftp.rs`) | OK |
| Revocación TLS desactivada (`mode = off`, valor por defecto) | `crates/friki-core/src/config.rs` (`RevocationMode`) | Sin aviso. Es el valor por defecto, no una degradación respecto a lo normal | N/A |
| Telnet sin TLS | `crates/friki-telnet/src/lib.rs` (`connect_with`, rama `None`) | Antes no había rastro. **Corregido**: línea «Telnet sin TLS: el tráfico, incluidas las contraseñas, viaja en claro» en la sesión (no en RAW ni TN3270, donde se mezclaría con los datos) | FALTA → OK |
| FTP sin TLS, o `--insecure-plaintext` | `crates/friki-cli/src/xfer.rs` (`check_plaintext`) | `eprintln!` siempre que no hay TLS; sin `--insecure-plaintext`, un usuario no anónimo se bloquea | OK |
| FTP en claro en la app | `apps/desktop/src/components/HostForm.svelte` | Se elige a mano por host, con aviso en el formulario; por defecto es FTPS y no baja a claro | OK |
| FTPS: certificado que no pasa la verificación (cadena, nombre o caducidad) | `crates/friki-xfer/src/ftp.rs` (`Verifier`), `apps/desktop/src-tauri/src/cmd/ftp.rs` | Diálogo de huella antes de mandar la contraseña. Si cambia, diálogo con las dos y no se guarda. Revocado: se rechaza. En la CLI, siempre error | OK (diálogo) |
| S3 sobre `http://` no local (`FRIKI_S3_INSECURE=1`) | `crates/friki-xfer/src/s3.rs` (`S3Fs::new`) | Antes, opt-in silencioso. **Corregido**: `eprintln!` con el host (no la URL completa) y aviso de credenciales en claro | FALTA → OK |
| RDP: certificado desconocido (TOFU, sin validar cadena) | `crates/friki-rdp/src/session.rs` (`connect`, `DangerouslyAcceptInvalidCertificate`; `check_cert`) | Diálogo de huella en la app de escritorio (`apps/desktop/src-tauri/src/cmd/rdp.rs`). `friki-rdp` no tiene canal de avisos y no se ha añadido | OK (diálogo) |
| RDP: certificado cambiado aceptado | `crates/friki-rdp/src/session.rs` (`check_cert`, `changed`) | Diálogo con las dos huellas. Con `AcceptAndSave` no se guarda. Sin línea de log (mismo motivo que arriba) | OK (diálogo) |
| RDP: certificado revocado | `crates/friki-rdp/src/session.rs` (`check_cert`) | Rechazo (`CertRejected`) | N/A |
| tn3270 | `crates/friki-tn3270/src/session.rs` | Solo TCP en claro: no hay modo cifrado que se degrade ni opción para elegirlo | N/A |
| Script con `--allow-read/--allow-write/--allow-connect` (CLI) | `crates/friki-cli/src/script.rs` (`run`) | Antes, ningún rastro. **Corregido**: `eprintln!` con el número de rutas de lectura y escritura y si hay conexión | FALTA → OK |
| Script en la TUI (permisos de `script_perms`) | `crates/friki-tui/src/app.rs` (`script_perms`, `open_modal(script_dialog)`) | La TUI abre un diálogo antes de ejecutar; `connect`/`config` solo si el script está en `scripts_dir` con permisos no escribibles por grupo u otros. Restringe, no relaja | OK (diálogo) |
| TFTP con escritura (`--allow-write`) | `crates/friki-cli/src/net.rs` | Línea de arranque «TFTP en ... (lectura y escritura)» | OK |
| Pegado sin bracketed paste | `crates/friki-term/src/lib.rs` (`paste_needs_confirmation`, `encode_paste`), `crates/friki-tui/src/app.rs` (~1241) | Con texto de varias líneas y sin bracketed paste, la TUI pide confirmación. `encode_paste` quita secuencias de control (endurece, no relaja) | OK (diálogo) |
| Contraseñas guardadas en el llavero | `crates/friki-core/src/secrets.rs`, `apps/desktop/src-tauri/src/cmd/term.rs` (`commit`) | Solo si el usuario marca «recordar». Sin fallback a texto plano: si el llavero falla, error. Ver nota sobre `let _ =` | OK |
| Clave privada con permisos abiertos | `crates/friki-ssh/src/auth.rs` (`load_key`, `too_open`) | Aviso «clave ... ignorada: permisos ... demasiado abiertos» en `warnings`. Restringe | OK |

## Notas

- `apps/desktop/src-tauri/src/cmd/term.rs` (`commit`): `let _ = friki_core::secrets::set(...)`. Si el llavero falla, la conexión sigue y la contraseña no se recuerda, sin aviso. No relaja la seguridad (no se guarda nada), pero el usuario no se entera. No se ha tocado.
- Avisos por `eprintln!` (FTP, S3, script de la CLI): en la TUI se escriben sobre la pantalla. Ninguno de los nuevos corre en la TUI; el de S3 sí puede hacerlo si la TUI usa el backend S3 (no comprobado).
- `friki-rdp` no tiene canal de avisos. Añadirlo quedaría fuera de un cambio sencillo: los diálogos de RDP son el rastro actual.
- El aviso nuevo de clave cambiada en `verifier.rs` no tiene prueba propia (la prueba `changed_nunca_guarda` no inspecciona `warnings`).
- Secretos: ningún aviso nuevo escribe contraseñas, claves ni URLs completas.
