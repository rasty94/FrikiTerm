# Cambios

## Sin publicar

- **X11 restringido (como `ssh -X`).** Nueva opción por host («X11 no confiable») y `--x11-untrusted` en la CLI. Caduca a los 20 minutos y, si no se puede activar, no se reenvía X11. Por defecto sigue siendo confiable.
- Exportar a ssh_config: los hosts con X11 llevan también `ForwardX11Trusted`.
- macOS: el aviso de permiso de red local sale en español o inglés.
- **Cliente FTP y FTPS** (Desktop y Android). Un host puede ser FTP: al conectar se abre en el panel de ficheros, con la misma cola que SFTP. Va cifrado por defecto (`AUTH TLS` o implícito); el FTP en claro se elige a mano. Los certificados autofirmados se confirman por su huella la primera vez. Acceso anónimo, modos pasivo y activo, y nombres de fichero en Latin-1 y otros juegos de caracteres para servidores antiguos.
- **«Buscar en la red» también encuentra servidores FTP** (puerto 21 por defecto).
- La vista «SFTP» se llama ahora «Ficheros».
- `friki ftp`: ya no da por fallida una subida cuando el servidor no permite cambiar la fecha (vsftpd), y reutiliza las conexiones en vez de abrir una por fichero.
- **Pegar en el terminal (Desktop) ya no puede ejecutar órdenes ocultas.** Se quitan las secuencias de escape del texto y se pide confirmación si quedan caracteres de control o si un salto de línea se ejecutaría al pegar; también con el botón central, al arrastrar y con difusión a varios paneles.
- Desktop: «Importar de…» vuelve a funcionar en la app instalada (faltaba un permiso).
- Desktop: renombrar, transferir o subir un fichero pregunta antes de sobrescribir; desconectar los ficheros ya no cierra el terminal que comparte la conexión.
- Desktop: el diálogo de autenticación dice qué host pregunta, se avisa de los ficheros de sesión que no se han podido leer y una sesión RDP en segundo plano ya no escribe en el portapapeles.
- TN3270: un registro malicioso ya no congela el terminal ni provoca respuestas sin límite.
- TUI: la memoria ya no crece sin fin con una salida masiva en sesiones locales, Telnet, serie y TN3270 (en SSH, pendiente); se avisa de los ficheros de sesión con errores y el terminal se restaura al recibir SIGTERM o SIGHUP.
- Zmodem: el tope de tamaño cuenta también los ficheros a medias.
- Registro con entrada activada: la contraseña se oculta aunque el aviso llegue troceado o seguido de otras líneas.
- **`friki sync --both` ya no pisa ediciones locales ni borra ficheros que no se habían subido.** La referencia guarda solo lo que coincide en los dos lados, y con alguna copia fallida no se borra nada. La primera sincronización tras actualizar empieza sin referencia: no borra, gana la fecha más nueva y pueden reaparecer ficheros borrados desde la última.
- `friki sync` no borra ni pisa en un lado lo que en el otro es un enlace simbólico o un fichero especial.
- Subidas y descargas: reanudar ya no mezcla dos versiones del fichero, y sobrescribir por SFTP no destruye el anterior si algo falla.
- Un fichero de sesión con una errata ya no impide cargar los demás hosts, ni se sobrescribe.
- Importar de `ssh_config`: los alias de `ProxyJump` se resuelven con los datos del salto.
- El reenvío X11 se describe como lo que es: confiable, como `ssh -Y`.
- **Claves RSA: ya no se firma con SHA-1.** Si el servidor no admite `rsa-sha2`, la conexión falla; para un equipo antiguo, activa los algoritmos heredados en ese host.
- **Olvidar la clave guardada de un servidor**: `friki known-hosts remove <host> [-p puerto]` y, en Desktop, desde el host. Enseña las huellas y pide confirmación.
- Al borrar un host se borra también su contraseña del llavero.
- Desktop: una salida masiva en sesiones locales y Telnet ya no llena la memoria (en SSH y serie, pendiente).
- Desktop: recargar la ventana cierra las sesiones que quedaban abiertas sin dueño.
- Desktop: un diálogo que aparece mientras escribes en el terminal ya no recibe esas teclas.
- Android: los datos de la app quedan fuera de la copia de seguridad y de la transferencia a otro dispositivo.
- FTPS: una descarga cortada a medias ya no se da por buena si el servidor informa del tamaño del fichero.
- SFTP: un fichero con una fecha anterior a 1970 o posterior a 2106 se copia igualmente, sin conservar la fecha.
- Servidor TFTP: los paquetes no válidos ya no ocupan un hueco, y a los de error no se les contesta.
- RDP: un servidor que deja de contestar ya no cuelga la sesión, y una pantalla muy fragmentada ya no la bloquea.
- **Enviar ficheros por Xmodem e Ymodem en sesiones serie** (Desktop): clic derecho en el terminal, con avance y cancelación. Sirve para mandar el firmware a un equipo sin red. Recibir todavía no se puede.
- Puerto serie: a pocos baudios, o si el equipo frena por RTS/CTS, un envío largo ya no corta la escritura.
- Dependencias al día: Tauri 2.13, y `glib` 0.22 en Linux (corrige GHSA-wrw7-89jp-8q8g).

## v0.1.9 (2026-12-27) — SFTP más rápido, herramientas de host y parámetros de SSH y SFTP en Ajustes

La 0.1.8 no llegó a publicarse: la app de escritorio no compilaba en Windows. Esta versión lo corrige y trae todas sus novedades.

- **SFTP más rápido con servidores que no están al lado.** Una carpeta con muchos ficheros pequeños se copia de ocho en ocho en vez de uno a uno (los de más de 1 MB siguen yendo de uno en uno), se subsana una espera de unos 40 ms por petición y al subir se aprovecha la misma ventana que usa `sftp`. Vale para Desktop y para `friki get/put/cp`.
- **Corregido**: al bajar un fichero de varios MB por una línea lenta (por debajo de unos 400 KB/s), la copia podía cortarse por tiempo agotado y reintentarse.
- **Parámetros generales de SSH y SFTP en Ajustes** (Desktop). SSH: tiempo máximo para conectar, comprobación de que la conexión sigue viva y reconexión automática; valen para los hosts que conservan el valor de fábrica, y si un host tiene uno propio manda el suyo. SFTP: transferencias y ficheros a la vez, reintentos y límite de velocidad.
- Si se cae la conexión con varias copias en marcha, se reconecta una sola vez.
- **Ficha del host** (Desktop, solo SSH; clic derecho sobre un host): sistema, tiempo encendido, carga, memoria, discos, servicios de systemd, contenedores de Docker o Podman y puertos a la escucha. Solo lee, sin `sudo` y sin instalar nada. Desde ella se ve el registro o el estado de un servicio, se entra en un contenedor, se reinician, y se actualiza, reinicia o apaga el equipo: el comando se escribe en una pestaña nueva, a la vista, y lo que cambia algo pide antes confirmación con el host y el comando.
- **Más acciones en el clic derecho de un host**: comprobar si responde, encenderlo por red (con el campo nuevo «Dirección MAC»), copiar la dirección o el comando `ssh`, e instalar una clave.
- **Buscar equipos en la red al añadir un host** (Desktop, no en Android): «Buscar en la red», en el formulario, prueba los puertos de SSH y RDP en la red local y rellena el formulario con el equipo elegido, también la MAC si el sistema la conoce. La red y los puertos se pueden cambiar. Solo redes privadas, hasta /22, y sin intentar entrar en ningún equipo.
- **Comandos típicos** en Snippets: once comandos de consulta para Linux que se añaden a los tuyos y se pueden editar.
- **El SFTP se abre en tu carpeta personal** del servidor, no en `/`.
- Dependencias al día y auditadas.

**In English:** 0.1.8 was never released because the desktop app did not build on Windows; this version fixes that. SFTP is faster on servers that are not next door: folders with many small files copy eight at a time, a delay of about 40 ms per request is gone, and uploads keep as much data in flight as `sftp` does. Downloads over slow links no longer time out and retry. The desktop settings now include general SSH and SFTP parameters: timeouts, keepalive, reconnection, simultaneous transfers, retries and a speed limit. New host status page (system, load, memory, disks, services, containers, ports) with actions that type the command in a new, visible tab; new host menu actions (check, Wake-on-LAN, copy, install key); a set of common query commands for Snippets; and SFTP now opens in your home folder. The host form can search your local network for SSH and RDP servers, with editable network and ports.

## v0.1.7 (2026-12-27) — SFTP completo, contraseñas de host, botones desde la terminal y RDP con sonido y carpeta

- **SFTP en Desktop: subir y descargar** con botones, con el clic derecho y arrastrando filas de un panel a otro. «Subir ficheros…» abre el selector del sistema (no en Android). Al terminar, los paneles se actualizan solos.
- **Corregido**: soltar ficheros del sistema sobre el panel remoto no funcionaba en pantallas Retina, y arrastrar filas entre paneles no funcionaba en la app.
- **Botones de acceso rápido editables desde la terminal**: añadir y editar en la propia barra; con el clic derecho sobre un botón, editarlo o quitarlo. También en el menú de la terminal, por si no queda ninguna barra.
- **Recargar la carpeta** en SFTP, local o remota, con un botón o el clic derecho.
- **Velocidad de cada transferencia** en la cola de Desktop: la reciente mientras copia y la media al terminar.
- **Enlaces simbólicos**: en Desktop se abren como carpetas y se transfieren con el contenido de su destino; los rotos se avisan. En toda la herramienta, transferir un enlace pedido expresamente copia su destino (antes acababa «bien» sin copiar nada). Los que hay dentro de una carpeta copiada entera se siguen saltando, y en local no se sale de la carpeta elegida.
- **Corregido**: las acciones del clic derecho sobre un host no hacían nada.
- **Contraseña en el formulario del host** (SSH y RDP): se guarda en el llavero del sistema y se puede olvidar desde ahí.
- **Corregido: «Recordar» no aparecía** en los servidores que piden la contraseña por `keyboard-interactive`, y al reconectar se volvía a pedir una contraseña ya guardada. Si el llavero falla al guardar, ahora se avisa.
- **RDP: sonido del equipo remoto** (`rdp_audio`, desactivado por defecto; casilla en el formulario del host). Sin probar contra Windows.
- **RDP: carpeta compartida** (`rdp_drive`, ninguna por defecto): el equipo remoto la ve como una unidad. De solo lectura salvo que se marque `rdp_drive_write`; no puede salir de ella. Sin probar contra Windows.
- En Linux, la app de escritorio necesita ALSA (`libasound2-dev` para compilar).

**In English:** SFTP in the desktop app can now upload and download with buttons, right-click or drag and drop, shows transfer speed, follows symbolic links and can reload a folder. SSH and RDP passwords can be set in the host form and are kept in the system keychain, and "Remember" now also works on servers that ask through keyboard-interactive. Quick buttons can be edited from the terminal, and the hosts' right-click menu works again. RDP gains remote sound and a shared folder (read-only unless you allow writing); both are off by default and have not been tested against Windows yet.

## v0.1.6 (2026-12-19) — Multi-idioma (español e inglés) e importar de .rdp, mRemoteNG y Remmina

- **Multi-idioma (español e inglés)** en todo el programa: Desktop (interfaz y mensajes del backend), TUI, CLI (también toda la ayuda de `--help`) y los mensajes de error y avisos de todos los crates. Por defecto, el idioma del sistema (español si empieza por `es`, si no inglés); se cambia en Ajustes de Desktop, con `language = "es"|"en"` en `config.toml`, con `FRIKI_LANG` o con `friki --lang es|en`. En inglés, las confirmaciones aceptan `y` además de `s`. Los textos propios de clap (`Usage:`, `Print help`) siguen en inglés. Detalles en `docs/I18N.md`.
- **Idioma desde la TUI**: prefijo + `l` (acción `language`) abre «Automático / Español / English»; cambia al momento y lo guarda en `config.toml` sin tocar el resto. Si en `[bindings]` ya tenías otra acción en `l`, FrikiTerm avisará de tecla repetida al arrancar: asigna `language` a otra tecla.
- **Notificación de Android** («N sesiones abiertas») en el idioma de la app.
- **Importar de más herramientas**: `friki sessions import --from rdp|mremoteng|remmina` y en «Importar de…» de Desktop. Ficheros `.rdp` de Escritorio remoto (dirección, puerto, usuario con dominio, portapapeles; UTF-16 o UTF-8), `confCons.xml` de mRemoteNG (SSH, Telnet, RAW y RDP, con carpetas) y `.remmina` de Remmina (SSH y RDP, grupo como carpeta, clave privada, túnel SSH como salto). Las contraseñas nunca se importan y lo que no tiene equivalente (RD Gateway, RemoteApp, redirecciones, protocolos sin soporte) queda en un aviso. Un `confCons.xml` cifrado entero se rechaza con un error claro. Nueva dependencia: `roxmltree` (lectura de XML sin DTD).

**In English:** FrikiTerm now speaks English as well as Spanish across the desktop app, the TUI, the CLI (including all `--help` text) and every error message, and imports sessions from `.rdp` files, mRemoteNG and Remmina. It follows the system language by default; choose it in Settings → Language, with `language` in `config.toml`, `FRIKI_LANG` or `friki --lang es|en`.

## v0.1.5 (2026-12-19) — Plantillas de sesión, importar de PuTTY y SecureCRT, y RDP por bastión

- **Importar de PuTTY y SecureCRT**: `friki sessions import --from putty|securecrt <ruta> [--dry-run]` y «Importar de…» en Desktop (no en Android). PuTTY: el `.reg` exportado del registro (`HKCU\Software\SimonTatham\PuTTY\Sessions`) o la carpeta `~/.putty/sessions`; traduce host, puerto, usuario, protocolo (SSH, Telnet, RAW, serie), terminal, juego de caracteres y proxy SOCKS5/HTTP. SecureCRT: la carpeta `Sessions` (sus subcarpetas pasan a carpetas) o un `.ini`; SSH2 y Telnet. Nunca se importan contraseñas; las claves `.ppk`, rlogin, SSH1 y lo que no se traduce dejan un aviso. Las sesiones que ya existen no se pisan. Termius no está porque no documenta ninguna exportación de hosts. Probado con ficheros de ejemplo, no con exportaciones reales.
- **Avisos de seguridad**: queda constancia cuando se acepta una sola vez una clave de host cambiada, al conectar por Telnet sin TLS, con S3 en claro (`FRIKI_S3_INSECURE=1`) y al dar permisos ampliados a `friki script`. Inventario de lo que se relaja y dónde queda el rastro en `docs/SEGURIDAD-DEGRADACIONES.md`.
- **CP437**: juego de caracteres de las consolas IBM PC y BBS (`encoding = "cp437"`), también en el selector de Desktop.
- **Scripts**: `crt.GetScriptTab().Caption` devuelve en la TUI el nombre de la pestaña.
- **Sesiones con plantilla**: campo `template = "<sesión>"`: la sesión hereda todo lo que su fichero no escribe (también en cadena, hasta 8 niveles; un ciclo o una plantilla inexistente dan un error claro). `is_template = true` marca una sesión como plantilla. Al guardar solo se escribe lo que difiere de la plantilla, y no se puede borrar una plantilla que otras sesiones usan. `sessions list` la muestra; Desktop tiene selector «Plantilla» y casilla «Es plantilla». Límite: un campo opcional que la plantilla rellena no se puede vaciar desde la sesión hija.
- **Juego de caracteres por sesión**: campo `encoding` (por defecto `utf-8`; etiquetas WHATWG como `iso-8859-1`, `windows-1252`, `iso-8859-15`, `koi8-r`, `shift_jis`, `euc-kr`), `--encoding` en la CLI y selector en Desktop. Se convierte en el emulador (SSH, Telnet, Raw y serie) y en la terminal de Desktop; el registro y las transferencias Zmodem/Kermit/XMODEM siguen viendo los bytes tal cual. Probado con pruebas unitarias, no contra un equipo real.
- **RDP por bastión SSH (Desktop)**: campo «Llegar por (bastión SSH)» (`rdp_via`, nombre de una sesión SSH guardada): el escritorio va por un canal `direct-tcpip` del bastión, sin exponer el 3389 ni abrir puertos locales. El bastión pasa por la misma verificación de `known_hosts` y autenticación que una sesión SSH, y la huella del certificado RDP se guarda con el nombre del host real. Probado contra el servidor RDP falso a través del OpenSSH de pruebas; no contra Windows.
- **SFTP en Android**: el panel local trabaja en `Android/data/<app>/files/Download/FrikiTerm` (sin permisos, visible desde el gestor de archivos); no se puede elegir otra carpeta (la ruta se muestra en el propio panel). Sin probar aún en un dispositivo.
- **Revocación TLS en Desktop**: el formulario de un host Telnet/TLS tiene el modo de revocación (desactivada, `soft`, `strict`) y la lista de CRL, con el mismo aviso que el backend si se activa sin CRL.
- **Scripts**: `crt.Application.Version`, `crt.GetScriptTab()` (la pestaña del propio script: `Screen`, `Session`, `Caption`), `crt.FileTransfer` (los mismos permisos que `crt.FileSystem`) y `crt.OpenSessionConfiguration(nombre).GetOption(...)` de solo lectura (host, puerto, usuario y protocolo; nunca secretos), con un permiso nuevo `config` denegado por defecto: en la TUI solo lo tienen los scripts de confianza y en la CLI nunca.

## v0.1.4 (2026-12-18) — RDP (prototipo), paquetes RPM y reconexión SSH

La v0.1.3 no llegó a publicarse: su etiqueta quedó sin release y estos cambios salen en la v0.1.4.

- **TLS**: SNI en Telnet/TLS y FTPS (rustls lo envía con nombres DNS, no con IP; probado con un servidor local) y ALPN `ftp` en FTPS (Telnet no tiene identificador ALPN). Revocación por CRL opcional y desactivada por defecto: campo `tls_revocation` (`mode = "soft" | "strict"`, `crl_files`) en la sesión Telnet/TLS y `--revocation soft|strict --crl <fichero>` en `friki telnet` y `friki ftp`. Un certificado revocado se rechaza siempre; lo que ninguna CRL cubre se rechaza en `strict` y en `soft` se acepta dejando un aviso. No hay OCSP: rustls no valida la respuesta grapada y consultar al respondedor exigiría un cliente HTTP propio. Probado en local con CRL generadas en la prueba.
- **Keepalive, reconexión y timeouts**: nuevos campos de sesión `keepalive_max` (keepalives sin respuesta antes de dar la conexión por perdida, 3 por defecto, como `ServerAliveCountMax`) y `reconnect_attempts` (reconexión automática de SSH, desactivada por defecto; espera de 1 s, 2 s, 4 s... hasta 30 s). Al caer la conexión la TUI y Desktop avisan («reconectando... intento N de M») y abren un shell nuevo en el mismo panel (no se conserva el estado remoto). `friki` acepta `--connect-timeout`, `--keepalive`, `--keepalive-max` y `--reconnect`; Desktop los muestra en el formulario de host. Los ficheros anteriores cargan sin cambios.
- **SSH**: reenvío de X11 opt-in y no confiable, como `ssh -X` (`friki ssh -X`, casilla en el formulario del host, `forward_x11` en la sesión). Usa una cookie falsa hacia el servidor y la real de `xauth` hacia el X local (sin `xauth`, conecta sin autenticación); rechaza canales X11 no pedidos. Riesgo: el remoto puede ver tu pantalla y teclado mientras dure la sesión. Solo en escritorio (en Android se avisa y no se reenvía).
- **Paquetes RPM**: `friki` para Rocky Linux/RHEL 9 y 10 (x86_64 y aarch64) y la app de escritorio para Rocky Linux/RHEL 10 x86_64 (con EPEL). En EL9 no hay paquete de la app: Tauri 2 necesita WebKitGTK 4.1, que EL9 no trae.
- **Scripts**: `friki script` responde a las consultas de la terminal del remoto (posición del cursor y tipo de terminal); antes se descartaban y algunos programas se quedaban esperando.
- **Terminal**: emulación SCO ANSI (`TERM=scoansi`) con sus teclas de función y de edición. Los colores y el cursor propios de SCO se ignoran sin dejar basura en pantalla.
- **Sesiones**: `friki sessions export-ssh-config` escribe las sesiones SSH como bloques `Host` de `~/.ssh/config` (sin secretos; no sobrescribe un fichero sin `--force`).
- **Claves de host**: `friki known-hosts import` añade las entradas de `~/.ssh/known_hosts` (u otro fichero) sin duplicarlas, incluidas las de nombre con hash (`|1|…`) y las revocadas.
- **Configuración**: los ficheros llevan versión de esquema; una versión futura de la app da un error claro en lugar de leerlos mal.
- **Certificados OpenSSH de usuario**: junto a cada clave se usa su `<clave>-cert.pub` (o los de `certificate_files` / `CertificateFile`), primero el certificado y después la clave sola, como OpenSSH; también los certificados del agente. Probado con Ed25519.
- **Proxy de salida por sesión**: campo `proxy` (`http://host:puerto` con HTTP CONNECT, o `socks5://host:puerto` sin autenticación, con el nombre resuelto por el proxy), opción `--proxy` en la CLI y campo «Proxy de salida» en Desktop. Se valida al cargar la sesión; no admite credenciales. Con ProxyJump se aplica al primer salto.
- **RDP (prototipo, Desktop)**: hosts de tipo RDP con NLA (NTLM), certificado del servidor verificado por huella como `known_hosts`, escritorio con teclado y ratón, y calidad por host (`auto`, `low`, `medium`, `high`); en `auto` ajusta los fotogramas por segundo según la latencia, el ancho de banda y el pintado. Probado contra un servidor RDP de pruebas, todavía no contra Windows.
- **RDP**: la resolución sigue al tamaño de la ventana sin cortar la sesión (si el servidor no lo admite, la imagen se escala), y portapapeles de texto en los dos sentidos (hasta 1 MiB), desactivable por host. Se rechaza un tamaño de escritorio anunciado fuera de 200–8192 píxeles o mayor que 8K.
- **RDP**: conexión rápida con `rdp://usuario@host:puerto` (puerto 3389 por defecto, `DOMINIO\usuario` admitido), con la misma verificación de certificado y NLA que un host guardado; la contraseña solo se guarda si se marca la casilla. Al restaurar el espacio de trabajo, un host RDP guardado ya no se abre como terminal.
- **RDP**: con `FRIKI_RDP_STATS=<fichero>` la app registra una línea por segundo con las medidas del modo automático (latencia, ancho de banda, fotogramas, perfil), sin datos de pantalla ni del portapapeles, para afinarlo con conexiones reales (`docs/RDP-CALIDAD.md`).
- **RDP**: se ve el cursor del servidor (con su forma y su punto activo, oculto o el normal); los de más de 128×128 se reducen.

## v0.1.2 (2026-12-15) — App de Android (beta)

- **Android (beta)**: APK firmado para aarch64 (Android 7.0+) en GitHub Releases, solo SSH (sin SFTP ni puerto serie), con firma cosign y checksum como el resto.
- **Interfaz móvil**: navegación inferior, vistas en una columna y fila de teclas extra (Ctrl fijado, Esc, Tab, flechas, símbolos) sobre el teclado en pantalla.
- **Android**: sin puerto serie, sin importar `~/.ssh/config` y sin «Mostrar» el registro, que allí no aplican.
- **Android**: los enlaces del terminal se abren con un toque en el navegador del sistema, y las claves privadas se importan desde el selector de ficheros al almacén de la app.
- **Android**: las claves importadas conservan el nombre real del fichero (antes, desde «Recientes» o Descargas, quedaban como `clave`, `clave-2`…).
- **Terminal**: las teclas pulsadas muy seguidas ya no llegan desordenadas al servidor (cada escritura espera a la anterior).
- **Interfaz móvil**: las cabeceras de Llavero, Snippets y Ajustes ya no quedan tapadas por el contenido cuando su texto ocupa dos líneas (la versión, en Ajustes).
- **Android**: la lista de claves del Llavero ya no falla por no haber directorio personal.
- **Android**: sin SFTP en la beta (ni en la navegación ni en el menú de los hosts), hasta diseñar su panel local allí.
- **Android**: el botón atrás cierra el diálogo abierto; si no hay ninguno, vuelve a Hosts, y estando en Hosts manda la app al fondo sin cortar las sesiones.
- **Terminal**: cerrar una pestaña cierra también su sesión; desde v0.1.0 la conexión seguía abierta en segundo plano hasta salir de la app.
- **Android**: mientras haya sesiones abiertas, un servicio en primer plano con notificación («N sesiones abiertas») las mantiene al cambiar de app; sin él, Android cortaba la red a los pocos segundos. Quitar la app de Recientes cierra las sesiones.
- **Android**: los secretos (contraseñas, frases de claves y semillas OTP) se guardan cifrados con una clave del Android Keystore; la configuración, en el directorio privado de la app.

## v0.1.1 (2026-12-14)

- **Seguridad**: dependencias al día por RUSTSEC-2026-0620, 0649, 0650, 0659, 0662 y 0675 (`curve25519-dalek`, `ecdsa`, `p521`, `serde_json`) y crates retirados (`serde`, `pin-project-lite`, `sha2`).
- **Icono de Desktop**: la mascota de Frikiteam.es.
- **OTP integrado**: códigos TOTP y HOTP con el secreto en el llavero del sistema; alta por URI `otpauth://` o a mano. En Desktop, sección «OTP» en Llavero con cuenta atrás y copiar.
- **MFA con OTP**: un host SSH puede vincular una entrada OTP; su código responde solo la pregunta de keyboard-interactive del destino que contenga el texto configurado (no la de un salto de ProxyJump).
- **Barras de botones** (Desktop): varias barras con nombre bajo el terminal; cada botón envía un snippet o un texto propio con escapes (`\r`, `\e`, `\x03`…) al panel activo o, con difusión, a todos. Se editan en Snippets; cada host puede fijar la barra con la que se abre. Primera vez: barras de ejemplo (Linux, Red, Docker).
- La versión se muestra en Ajustes.

## v0.1.0 (2026-11-25)

Primera versión.

- **SSH-2**: sesión interactiva (TUI) y `exec`; claves Ed25519/ECDSA/RSA, agente (Unix y Windows: pipes de OpenSSH y Pageant), keyboard-interactive, PKCS#11 y GSSAPI opcionales; `known_hosts` compatible con OpenSSH; algoritmos seguros con strict KEX y sin compresión; ProxyJump, `-L/-R/-D`, reenvío de agente solo en shell interactivo.
- **Terminal**: pestañas y paneles, atajos configurables, perfiles y emulaciones (xterm, VT100/220, Linux, ANSI, Wyse 50/60, TVI 910/925, TN3270), búsqueda, modo copia, respuestas DSR/DA y reenvío del ratón; log de sesión con enmascarado de contraseñas.
- **Otros protocolos**: Telnet y Telnet/TLS, RAW, puerto serie, shell local.
- **Transferencia**: SFTP, SCP, FTP/FTPS, HTTP/S (solo lectura) y S3; cola con reintentos, reanudación y límite de ancho de banda; `sync` con filtros, caché y protección ante raíces vacías; X/Y/Zmodem y Kermit en la terminal; servidor TFTP.
- **Automatización**: CLI con `--json`, scripting Rhai con sandbox, `pubkey-install`, `keygen`.
- **Distribución**: binarios para macOS (arm64/x86_64), Linux (x86_64/aarch64, `.deb`) y Windows (x86_64), firmados con cosign y con atestación de procedencia; página man y completions.
