# FrikiTerm

> **In English:** FrikiTerm is an SSH/terminal client (CLI, TUI and Tauri desktop app) written from scratch in Rust. The interface speaks Spanish and English: it follows the system language by default; use `friki --lang en`, `language = "en"` in `config.toml`, `FRIKI_LANG=en` or Settings → Language in the desktop app. The documentation is in Spanish.

Cliente SSH/terminal propio, escrito desde cero a partir de los RFC y de los requisitos de [TODO.md](TODO.md) (sala limpia: no copia ni traduce código de ningún producto). Arquitectura y contrato entre crates en [ARCHITECTURE.md](ARCHITECTURE.md).

```sh
export PATH="/opt/homebrew/opt/rustup/bin:$PATH"
cargo run -p friki-cli -- ssh usuario@host          # sesión interactiva (Ctrl+] q para salir)
cargo run -p friki-cli -- exec usuario@host uname -a
cargo run -p friki-cli -- sessions import-ssh-config
```

### Referencia rápida de `friki`

`friki` sin argumentos abre la TUI con el selector de sesiones. `destino` es una sesión guardada o `[user@]host[:puerto]`; los remotos se escriben `destino:ruta` (como scp; IPv6 entre corchetes).

| Orden | Qué hace |
|---|---|
| `ssh destino` / `exec destino cmd` | Sesión en la TUI / orden remota sin TUI (`--json`) |
| `fwd destino -L … -R … -D …` | Mantiene las redirecciones hasta Ctrl+C y las imprime |
| `ls destino:ruta` | Lista por SFTP (`--json`) |
| `get destino:ruta [local]` · `put local… destino:ruta` | Descarga / sube por SFTP (`-r`) |
| `cp [-r] [--scp] origen… destino` | Estilo scp; SFTP por defecto, `--scp` fuerza SCP |
| `sync local destino:ruta [--down\|--both] [--delete] [--include g] [--exclude g] [--dry-run]` | Sincroniza; `--dry-run` imprime el plan |
| `ftp ls\|get\|put host[:puerto] … [--tls] [-u usuario]` | FTP/FTPS (con `--tls`, revocación opcional: `--revocation soft\|strict --crl fichero`); contraseña en `FRIKI_FTP_PASSWORD` o por prompt |
| `pubkey-install destino [-i clave.pub]` | Como `ssh-copy-id`, idempotente (`-I` = clave para autenticarse) |
| `script f.rhai [--target destino] [--allow-read d] [--allow-write d] [--allow-connect] [-- args]` | Script Rhai sin TUI; `crt.Quit(n)` fija el código de salida |
| `telnet host[:puerto] [--tls]` · `serial dispositivo [--baud N …]` · `serial list` · `shell [orden]` | Otros protocolos en la TUI |
| `sessions list\|add\|import-ssh-config\|export-ssh-config` · `known-hosts import\|remove` · `keygen` | Sesiones, known_hosts y claves |
| `sessions import --from putty\|securecrt\|rdp\|mremoteng\|remmina RUTA [--dry-run]` | Importa sesiones de PuTTY (`.reg`), SecureCRT (carpeta `Sessions`), Escritorio remoto (`.rdp` o carpeta de ellos), mRemoteNG (`confCons.xml`) o Remmina (`.remmina` o carpeta, sin recursión) sin sobrescribir; `--dry-run` lista sin guardar |

Opciones de conexión comunes: `-p`, `-l`, `-i`, `-J [user@]host[:puerto][,…]`, `--proxy http://host:puerto|socks5://host:puerto` (proxy de salida HTTP CONNECT o SOCKS5 sin autenticación ni credenciales; con `-J` se aplica al primer salto), `-L/-R [bind:]puerto:host:puerto`, `-D [bind:]puerto`, `-A`, `--require-strict-kex`, `--legacy-algorithms`. Las transferencias aceptan `--json` (eventos JSON por línea en stdout) y muestran barra de progreso en stderr si es un TTY.

Idioma: español o inglés. Por defecto, el del sistema (español si empieza por `es`; si no, inglés); se fija con `--lang es|en`, con `language = "es"|"en"` en `config.toml` o con `FRIKI_LANG`. En Desktop, en Ajustes → Idioma. Detalles en [docs/I18N.md](docs/I18N.md).

Códigos de salida: 0 correcto · 250 uso · 251 red · 252 autenticación · 253 clave de host · 254 otros (permisos o ruta inexistente incluidos). `man` y completions: `cargo run -p xtask -- assets`.

Pruebas contra un OpenSSH real en Docker:

```sh
eval "$(scripts/test-sshd.sh up)"
eval "$(scripts/test-telnetd.sh up)"
eval "$(scripts/test-ftpd.sh up)"
FRIKI_TEST_REQUIRED=1 cargo test --workspace -- --include-ignored
scripts/test-sshd.sh down
scripts/test-telnetd.sh down
scripts/test-ftpd.sh down
```

## FrikiTerm Desktop

Aplicación de escritorio (Tauri v2 + Svelte 5) en `apps/desktop`. Trabajo en curso: el backend y la UI se están completando por partes, así que todavía no hay binarios publicados.

```sh
cd apps/desktop
npm ci
npx tauri dev          # desarrollo, con recarga de la UI
npx tauri build        # empaquetado (dmg, deb, appimage, msi, nsis según plataforma)
```

En Linux hacen falta las dependencias de sistema de Tauri (`libwebkit2gtk-4.1-dev`, `librsvg2-dev`, `libdbus-1-dev`, `libasound2-dev`, `pkg-config`). Las comprobaciones de CI están en [`.github/workflows/desktop.yml`](.github/workflows/desktop.yml).
