#!/usr/bin/env bash
# Título y descripción de una release a partir de su sección del CHANGELOG.
#   scripts/release-notes.sh vX.Y.Z <fichero de notas>   -> escribe las notas e imprime el título
# La sección es «## vX.Y.Z (fecha)» con un lema opcional: «## vX.Y.Z (fecha) — lema».
# Falla si la sección no existe o está vacía: no se publica una release sin notas.
# Resumen en inglés opcional: un párrafo «**In English:** …» al final de la sección del CHANGELOG.
set -euo pipefail

tag="${1:?uso: release-notes.sh vX.Y.Z <fichero>}"
out="${2:?uso: release-notes.sh vX.Y.Z <fichero>}"
[[ "${tag}" =~ ^v[0-9]+\.[0-9]+\.[0-9]+$ ]] || { echo "versión no válida: ${tag}" >&2; exit 1; }
version="${tag#v}"
changelog="$(dirname "$0")/../CHANGELOG.md"

header="$(grep -m1 -E "^## ${tag//./\\.} " "${changelog}" || true)"
[ -n "${header}" ] || { echo "CHANGELOG.md no tiene sección «## ${tag} (fecha)»" >&2; exit 1; }
# Lo que sigue a « — » en la cabecera, si lo hay.
lema="$(sed -n 's/^## [^ ]* ([^)]*) — //p' <<<"${header}")"

body="$(awk -v h="${header}" '$0 == h {on=1; next} on && /^## / {exit} on' "${changelog}" |
  sed -e '/./,$!d' | sed -e ':a' -e '/^\n*$/{$d;N;ba' -e '}')"
[ -n "${body}" ] || { echo "la sección ${tag} del CHANGELOG está vacía" >&2; exit 1; }

repo="${GITHUB_REPOSITORY:-rasty94/FrikiTerm}"
cat >"${out}" <<EOF
> **English:** release notes are in Spanish; a summary in English follows them when the version has one («In English»). FrikiTerm itself is available in English: it follows the system language, or use \`friki --lang en\` / Settings → Language.

## Novedades

${body}

## Descargas

| Sistema | App de escritorio | CLI (\`friki\`) |
|---|---|---|
| Windows x64 | \`FrikiTerm_${version}_x64.msi\` o \`FrikiTerm_${version}_x64.exe\` | \`friki-${tag}-x86_64-pc-windows-msvc.zip\` |
| macOS Apple Silicon | \`FrikiTerm_${version}_aarch64.dmg\` | \`friki-${tag}-aarch64-apple-darwin.tar.gz\` |
| macOS Intel | \`FrikiTerm_${version}_x86_64.dmg\` | \`friki-${tag}-x86_64-apple-darwin.tar.gz\` |
| Debian/Ubuntu x86_64 | \`FrikiTerm_${version}_x86_64.deb\` | \`friki_${version}_amd64.deb\` |
| Debian/Ubuntu aarch64 | — | \`friki_${version}_arm64.deb\` |
| Rocky Linux/RHEL 10 x86_64 | \`FrikiTerm_${version}_x86_64.rpm\` (con EPEL) | \`friki-${version}-1.el9.x86_64.rpm\` |
| Rocky Linux/RHEL 9 x86_64 | — | \`friki-${version}-1.el9.x86_64.rpm\` |
| Rocky Linux/RHEL 9 y 10 aarch64 | — | \`friki-${version}-1.el9.aarch64.rpm\` |
| Otro Linux x86_64 | \`FrikiTerm_${version}_x86_64.AppImage\` | \`friki-${tag}-x86_64-unknown-linux-gnu.tar.gz\` |
| Otro Linux aarch64 | — | \`friki-${tag}-aarch64-unknown-linux-gnu.tar.gz\` |
| Android 7.0+ (beta: SSH y SFTP) | \`FrikiTerm_${version}_android-aarch64.apk\` | — |

## Verificar

Cada fichero va firmado con cosign (sin clave: la identidad es este workflow sobre la etiqueta \`${tag}\`) y lleva atestación de procedencia de GitHub.

\`\`\`sh
cosign verify-blob --bundle SHA256SUMS.sigstore.json \\
  --certificate-identity "https://github.com/${repo}/.github/workflows/release.yml@refs/tags/${tag}" \\
  --certificate-oidc-issuer "https://token.actions.githubusercontent.com" \\
  SHA256SUMS
sha256sum -c SHA256SUMS --ignore-missing   # en macOS: shasum -a 256 -c SHA256SUMS --ignore-missing
\`\`\`

Guía completa (atestación, instalación y avisos de Gatekeeper/SmartScreen): [docs/INSTALL.md](https://github.com/${repo}/blob/${tag}/docs/INSTALL.md).
EOF

if [ -n "${lema}" ]; then echo "FrikiTerm ${tag} — ${lema}"; else echo "FrikiTerm ${tag}"; fi
