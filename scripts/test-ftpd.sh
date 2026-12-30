#!/bin/sh
# Levanta o derriba los servidores FTP de docker/ftpd-test (solo 127.0.0.1, puertos fijos 22121-22539:
# el modo pasivo necesita el mismo número dentro y fuera); por debajo del 32768,
# donde empiezan los puertos temporales de Linux, para que otra conexión no los ocupe antes.
#   eval "$(scripts/test-ftpd.sh up)"   exporta FRIKI_TEST_FTP
#   scripts/test-ftpd.sh down           para y borra los contenedores
set -eu
ROOT=$(cd "$(dirname "$0")/.." && pwd)
case "${1:-}" in
up)
    up() { # paquete-servidor "paquetes de Debian" bloques de puertos...
        pkg=$1 deb=$2
        shift 2
        ports=
        for n in "$@"; do
            ports="$ports -p 127.0.0.1:${n}21:${n}21 -p 127.0.0.1:${n}30-${n}39:${n}30-${n}39"
        done
        docker rm -f "friki-ftpd-$pkg" >/dev/null 2>&1 || true
        docker build -q --build-arg PKG="$deb" -t "friki/ftpd-$pkg:local" "$ROOT/docker/ftpd-test" >&2
        # Pure-FTPd no arranca sin esas dos capacidades.
        # shellcheck disable=SC2086
        docker run -d --rm --cap-add SYS_NICE --cap-add DAC_READ_SEARCH --name "friki-ftpd-$pkg" $ports "friki/ftpd-$pkg:local" "$pkg" >&2
    }
    up vsftpd vsftpd 221 222 223
    up proftpd "proftpd-core proftpd-mod-crypto" 224
    up pure-ftpd pure-ftpd 225
    sleep 2
    echo "export FRIKI_TEST_FTP=1"
    ;;
down)
    docker rm -f friki-ftpd-vsftpd friki-ftpd-proftpd friki-ftpd-pure-ftpd >/dev/null 2>&1 || true
    ;;
*)
    echo "uso: $0 up|down" >&2
    exit 2
    ;;
esac
