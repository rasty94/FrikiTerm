# Instalación de friki

Esta guía cubre la instalación desde las releases firmadas, cómo verificar lo descargado y la compilación desde el código fuente.

## 1. Qué publica cada release

Cada release de GitHub (`https://github.com/rasty94/FrikiTerm/releases`) incluye:

| Fichero | Plataforma |
|---|---|
| `friki-vX.Y.Z-x86_64-unknown-linux-gnu.tar.gz` | Linux x86_64 |
| `friki-vX.Y.Z-aarch64-unknown-linux-gnu.tar.gz` | Linux aarch64 |
| `friki_X.Y.Z_amd64.deb` | Debian/Ubuntu x86_64 |
| `friki_X.Y.Z_arm64.deb` | Debian/Ubuntu aarch64 |
| `friki-X.Y.Z-1.el9.x86_64.rpm` | Rocky Linux/RHEL 9 y 10 x86_64 |
| `friki-X.Y.Z-1.el9.aarch64.rpm` | Rocky Linux/RHEL 9 y 10 aarch64 |
| `friki-vX.Y.Z-x86_64-apple-darwin.tar.gz` | macOS Intel |
| `friki-vX.Y.Z-aarch64-apple-darwin.tar.gz` | macOS Apple Silicon |
| `friki-vX.Y.Z-x86_64-pc-windows-msvc.zip` | Windows x86_64 |
| `FrikiTerm_X.Y.Z_aarch64.dmg` | App de escritorio, macOS Apple Silicon |
| `FrikiTerm_X.Y.Z_x86_64.dmg` | App de escritorio, macOS Intel |
| `FrikiTerm_X.Y.Z_x86_64.deb` | App de escritorio, Debian/Ubuntu x86_64 |
| `FrikiTerm_X.Y.Z_x86_64.rpm` | App de escritorio, Rocky Linux/RHEL 10 x86_64 (necesita EPEL) |
| `FrikiTerm_X.Y.Z_x86_64.AppImage` | App de escritorio, Linux x86_64 (portable) |
| `FrikiTerm_X.Y.Z_x64.msi` | App de escritorio, Windows x64 (instalador MSI) |
| `FrikiTerm_X.Y.Z_x64.exe` | App de escritorio, Windows x64 (instalador NSIS) |
| `FrikiTerm_X.Y.Z_android-aarch64.apk` | App de Android (beta: SSH y SFTP), aarch64 |
| `SHA256SUMS` | Hashes SHA-256 de todos los ficheros anteriores |
| `*.sigstore.json` | Firma keyless (cosign) de cada fichero y de `SHA256SUMS` |

Cada fichero lleva además una atestación de procedencia de GitHub (SLSA) generada por el workflow `.github/workflows/release.yml`.

Los paquetes `.deb` y `.rpm` no ejecutan scripts de mantenedor (ni al instalar ni al eliminar) y no se instalan como root más allá de lo que haga `dpkg`/`apt`.

## 2. Verificar antes de instalar

Conviene hacer los tres pasos: hash, firma y atestación. Sustituye `vX.Y.Z` y el nombre del fichero por los reales.

### 2.1 Firma de SHA256SUMS (cosign, keyless)

Instala [cosign](https://docs.sigstore.dev/cosign/system_config/installation/) y ejecuta:

```sh
cosign verify-blob \
  --bundle SHA256SUMS.sigstore.json \
  --certificate-identity "https://github.com/rasty94/FrikiTerm/.github/workflows/release.yml@refs/tags/vX.Y.Z" \
  --certificate-oidc-issuer "https://token.actions.githubusercontent.com" \
  SHA256SUMS
```

La identidad no es una clave pública del proyecto: es el workflow de release de este repositorio, ejecutado sobre la etiqueta `vX.Y.Z`. Si quieres aceptar cualquier versión, cambia `--certificate-identity` por `--certificate-identity-regexp '^https://github.com/rasty94/FrikiTerm/\.github/workflows/release\.yml@refs/tags/v'`.

### 2.2 Hash SHA-256

Con la firma de `SHA256SUMS` ya comprobada, verifica el fichero descargado contra esa lista:

```sh
# Linux
sha256sum -c SHA256SUMS --ignore-missing

# macOS
shasum -a 256 -c SHA256SUMS --ignore-missing
```

Debe aparecer `OK` para el fichero que vas a instalar.

### 2.3 Firma del fichero concreto (opcional)

```sh
cosign verify-blob \
  --bundle friki-vX.Y.Z-x86_64-unknown-linux-gnu.tar.gz.sigstore.json \
  --certificate-identity "https://github.com/rasty94/FrikiTerm/.github/workflows/release.yml@refs/tags/vX.Y.Z" \
  --certificate-oidc-issuer "https://token.actions.githubusercontent.com" \
  friki-vX.Y.Z-x86_64-unknown-linux-gnu.tar.gz
```

### 2.4 Atestación de procedencia (GitHub CLI)

Requiere [`gh`](https://cli.github.com/) 2.49 o posterior:

```sh
gh attestation verify friki-vX.Y.Z-x86_64-unknown-linux-gnu.tar.gz --repo rasty94/FrikiTerm
```

Esto confirma que el fichero se construyó en el workflow de este repositorio y no fuera de él.

## 3. Instalar

### Linux: paquete .deb

```sh
sudo apt install ./friki_X.Y.Z_amd64.deb
```

Usa `apt` con la ruta local (`./`) para que resuelva las dependencias declaradas. La lista de dependencias la calcula `cargo-deb` con `$auto` a partir de las librerías enlazadas (por ejemplo `libdbus-1-3` para el llavero del sistema).

La página man y las completions de bash, zsh y fish quedan instaladas en `/usr/share/man/man1/friki.1.gz` y en las rutas de completions habituales del sistema.

### Linux: paquete .rpm (Rocky Linux/RHEL 9 y 10)

```sh
sudo dnf install ./friki-X.Y.Z-1.el9.x86_64.rpm
```

Se compila en Rocky Linux 9 (glibc 2.34), así que el mismo paquete sirve en 9 y 10; el sufijo `el9` indica dónde se construyó. Las dependencias (glibc, `dbus-libs`) las calcula `rpmbuild` a partir de las librerías enlazadas. Página man y completions, en las mismas rutas que el `.deb`.

### Linux o macOS: tar.gz

```sh
tar -xzf friki-vX.Y.Z-<target>.tar.gz
install -m 755 friki-vX.Y.Z-<target>/friki ~/.local/bin/friki
```

Las completions van en `friki-vX.Y.Z-<target>/completions/`, y la página man en `friki-vX.Y.Z-<target>/friki.1` (en el tar.gz de Linux y macOS).

### Windows: zip

Descomprime `friki-vX.Y.Z-x86_64-pc-windows-msvc.zip` y ejecuta `friki.exe`. Para PowerShell, la completion es `completions\_friki.ps1`.

### Aplicación de escritorio (FrikiTerm Desktop)

La app de escritorio (Tauri v2) se publica con los mismos pasos de verificación de la sección 2 (SHA256SUMS, cosign y `gh attestation verify`); basta cambiar el nombre del fichero por el de la tabla.

Las apps **no están firmadas con un certificado de desarrollador** (ni notarizadas por Apple ni firmadas con Authenticode). Por eso el sistema las trata como no verificadas al abrirlas por primera vez. La integridad se comprueba con los pasos de la sección 2 antes de instalar.

**macOS (`.dmg`)**: el DMG va firmado ad-hoc (`codesign -s -`), lo que basta para que el binario arranque en Apple Silicon. Al descargarlo, macOS le pone el atributo de cuarentena y Gatekeeper lo bloquea ("no se puede abrir porque el desarrollador no se puede verificar"). Tras arrastrar la app a `/Applications`, quita la cuarentena:

```sh
xattr -dr com.apple.quarantine /Applications/FrikiTerm.app
```

Después ábrela normalmente. Alternativa desde la interfaz: Ajustes del Sistema > Privacidad y seguridad > "Abrir igualmente" (tras el primer intento de apertura).

**Windows (`.msi` o `.exe`)**: SmartScreen mostrará "Windows protegió su PC". Pulsa **Más información > Ejecutar de todas formas**.

**Linux**: `.deb` con `sudo apt install ./FrikiTerm_X.Y.Z_x86_64.deb`, o el AppImage: `chmod +x FrikiTerm_X.Y.Z_x86_64.AppImage && ./FrikiTerm_X.Y.Z_x86_64.AppImage`. No requiere firma adicional.

**Rocky Linux/RHEL 10**: `sudo dnf install epel-release && sudo dnf install ./FrikiTerm_X.Y.Z_x86_64.rpm`. `webkit2gtk4.1` viene de EPEL. En Rocky/RHEL 9 no hay paquete de la app: Tauri 2 necesita WebKitGTK 4.1 (libsoup 3) y EL9 solo trae la 4.0; allí queda el CLI (`.rpm` de arriba).

Sin notarización ni firma de Windows, las actualizaciones son manuales: descarga la nueva versión desde la release.

### Android (beta: SSH y SFTP)

El APK de la release (`FrikiTerm_X.Y.Z_android-aarch64.apk`) es una **beta**: SSH y SFTP (desde la v0.1.5). Requisitos: Android 7.0 o superior (API 24) y un dispositivo aarch64 (el habitual hoy en móviles y tabletas).

1. Verifica el APK con los pasos de la sección 2 (SHA256SUMS, cosign y `gh attestation verify`), cambiando el nombre del fichero.
2. Cópialo al dispositivo y ábrelo. Android pedirá permitir **instalar apps de origen desconocido** para la app desde la que lo abres (navegador o gestor de ficheros); es un ajuste por app y puedes retirarlo después.
3. Las actualizaciones son manuales: instala el APK nuevo encima (mismo certificado de firma, se conservan los datos).

SFTP guarda y sube los ficheros en `Android/data/<app>/files/Download/FrikiTerm` (no se puede elegir otra carpeta). Qué no hay en esta beta: puerto serie, RDP ni importar sesiones. La terminal local abre el shell de Android (`/system/bin/sh`), con lo poco que permite a una app. Qué hay que saber:

- Mientras haya sesiones abiertas, FrikiTerm muestra una notificación fija («N sesiones abiertas»): es el servicio en primer plano que mantiene la red al cambiar de app, porque sin él Android corta las conexiones a los pocos segundos. La primera vez, Android pide permiso para notificaciones; si se deniega, las sesiones se mantienen igual, pero la notificación no se ve. Quitar la app de Recientes cierra todas las sesiones.
- Las contraseñas, frases de clave y semillas OTP se guardan cifradas con Android Keystore.

**Para mantenedores: firma del APK.** Android exige un APK firmado; el job `build-android` de `release.yml` lo firma con un keystore propio que llega por secretos del entorno `release` (sección 5), y la firma cosign de la sección 2 va además, como en el resto de ficheros. El keystore se crea una sola vez y **no se pierde ni se cambia**: con otro certificado Android rechaza actualizar encima de lo instalado.

```sh
keytool -genkeypair -v -keystore frikiterm-release.jks -alias frikiterm \
  -keyalg RSA -keysize 4096 -validity 10000
base64 < frikiterm-release.jks | tr -d '\n' > frikiterm-release.jks.b64   # macOS y Linux
```

Guarda el `.jks` y sus contraseñas fuera del repositorio (gestor de contraseñas y copia offline). `.gitignore` ya excluye `*.jks`, `*.keystore` y `keystore.properties`.

Para compilar y firmar en local, crea `apps/desktop/src-tauri/gen/android/keystore.properties` (ignorado por git) con `storeFile`, `storePassword`, `keyAlias` y `keyPassword`; `app/build.gradle.kts` lo lee solo si existe, y sin él los builds de depuración siguen funcionando. Con JDK 17 y el NDK 28.2 (`ANDROID_HOME`, `NDK_HOME`): `npx tauri android build --apk --target aarch64` en `apps/desktop`.

### Idioma

FrikiTerm sale en español o en inglés según el idioma del sistema (español si empieza por `es`; si no, inglés). Para fijarlo: `friki --lang es|en`, `language = "es"|"en"` en `config.toml`, la variable `FRIKI_LANG`, o Ajustes → Idioma en la aplicación de escritorio. Ver [I18N.md](I18N.md).

## 4. Compilar desde el código fuente

Requisitos:

- Rust: la versión queda fijada en `rust-toolchain.toml`. `rustup` la instala sola al entrar en el repositorio.
- Linux: `libdbus-1-dev` y `pkg-config` (keyring del sistema); `libasound2-dev` para compilar la app de escritorio o todo el workspace (sonido por RDP).
- macOS y Windows: ninguna dependencia de sistema adicional.

```sh
git clone https://github.com/rasty94/FrikiTerm.git
cd FrikiTerm
cargo build --release --locked -p friki-cli
./target/release/friki --help
```

El binario queda en `target/release/friki` (`friki.exe` en Windows).

Features opcionales (`--features a,b`): `http` y `s3` (URLs `https://` y `s3://` en `get`/`put`/`cp`/`ls`; los binarios de la release las incluyen), `pkcs11` (claves en token) y `gssapi` (Kerberos, solo Unix, necesita `libkrb5-dev` en Debian/Ubuntu). Para compilar como la release: `cargo build --release --locked -p friki-cli --features http,s3`.

Para generar la página man y las completions (bash, zsh, fish, PowerShell):

```sh
cargo run --locked -p xtask -- assets
```

Los ficheros salen en `crates/friki-cli/assets/gen/` (`friki.1` y `completions/`), que están fuera de git.

Para generar el `.deb` localmente (solo Linux, con `dpkg-shlibdeps` disponible):

```sh
cargo install cargo-deb --locked --version 3.8.0
cargo run --locked -p xtask -- assets
cargo build --release --locked -p friki-cli --features http,s3
cargo deb --no-build -p friki-cli --output target/debian/
```

En macOS y Windows el `.deb` no se puede generar: `$auto` necesita `dpkg-shlibdeps`.

## 5. Para mantenedores: preparar el entorno de release

El job que firma y publica usa `environment: release`. Antes de la primera release hay que configurarlo en GitHub:

1. Settings > Environments > New environment: `release`. Añade revisores obligatorios (Required reviewers) y, si procede, desactiva la aprobación por quien lanzó el tag.
2. Settings > Rules > Rulesets (o Tags protegidos): protege el patrón de tag `v*` para que solo los mantenedores puedan crearlo, moverlo o borrarlo.
3. En el entorno `release`, restringe las ramas/tags de despliegue a `v*`.

Antes de firmar, el workflow ejecuta el job `verify` (fmt, clippy, tests, `cargo deny check`, `cargo audit -D warnings`); si falla, no se construye ni se publica nada.

### Secretos del APK de Android

El job `build-android` usa `environment: release` (así que la release pide aprobación dos veces: al compilar el APK y al firmar y publicar). En ese entorno (Settings > Environments > release > Environment secrets) hay que crear:

| Secreto | Contenido |
|---|---|
| `ANDROID_KEYSTORE_BASE64` | El contenido de `frikiterm-release.jks.b64` (el keystore en base64, una sola línea) |
| `ANDROID_KEYSTORE_PASSWORD` | Contraseña del keystore (`-storepass`) |
| `ANDROID_KEY_ALIAS` | El alias, p. ej. `frikiterm` |
| `ANDROID_KEY_PASSWORD` | Contraseña de la clave (la misma que la del keystore si `keytool` no preguntó otra) |

Sin ellos, el job falla al principio con un mensaje que nombra el secreto que falta, y la release no se publica.

### Publicar una versión

1. Sube la versión en `Cargo.toml` y en `apps/desktop/src-tauri/Cargo.toml` y `apps/desktop/package.json` (con `cargo update -w` en cada workspace y `npm install --package-lock-only` para los ficheros de bloqueo) y convierte «## Sin publicar» del `CHANGELOG.md` en `## vX.Y.Z (AAAA-MM-DD) — lema`. El lema es opcional y va al título de la release («FrikiTerm vX.Y.Z — lema»).
2. Ensayo: Actions > Release > Run workflow con `vX.Y.Z`. Compila y empaqueta todo salvo el APK firmado, no publica nada y muestra en el resumen del job la descripción que tendrá la release (`scripts/release-notes.sh`: la sección del CHANGELOG, la tabla de descargas y cómo verificar).
3. Si el ensayo pasa, crea y sube la etiqueta `vX.Y.Z`. El workflow falla antes de compilar si el CHANGELOG no tiene la sección de esa versión.
