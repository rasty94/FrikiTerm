#!/bin/sh
# Genera las claves de host en cada arranque (nunca se hornean en la imagen) y lanza los dos sshd.
set -eu
keys=/etc/friki-sshd/keys
[ -f "$keys/modern_ed25519" ] || ssh-keygen -q -t ed25519 -N '' -f "$keys/modern_ed25519"
[ -f "$keys/legacy_rsa" ] || ssh-keygen -q -t rsa -b 2048 -N '' -f "$keys/legacy_rsa"

[ -f "$keys/jump_ed25519" ] || ssh-keygen -q -t ed25519 -N '' -f "$keys/jump_ed25519"

# Variantes de la configuración moderna con UNA familia débil. Cada una debe fallar al negociar en
# el cliente seguro. Los puertos 2230-2233 son uno por familia; 2234 es muy antigua (group1, 3DES,
# SHA-1) y solo la alcanza el cliente con la feature `legacy`. Con un cifrado AEAD no se negocia
# MAC, por eso la variante de MAC fija aes256-ctr. En sshd gana el primer valor de cada directiva
# (salvo HostKey, que se acumula): los cambios van delante y la base sin Port ni PidFile detrás.
weak() { # puerto nombre directivas...
    port=$1; name=$2; shift 2
    { printf 'Port %s\nPidFile /run/sshd-%s.pid\n' "$port" "$name"
      printf '%s\n' "$@"
      grep -v -e '^Port' -e '^PidFile' /etc/friki-sshd/modern.conf; } > "/etc/friki-sshd/$name.conf"
    /usr/sbin/sshd -D -e -f "/etc/friki-sshd/$name.conf" &
}
weak 2230 weak-kex 'KexAlgorithms diffie-hellman-group14-sha1'
weak 2231 weak-cipher 'Ciphers aes128-cbc'
weak 2232 weak-mac 'Ciphers aes256-ctr' 'MACs hmac-sha1'
weak 2233 weak-hostkey "HostKey $keys/legacy_rsa" 'HostKeyAlgorithms ssh-rsa'
weak 2234 ancient "HostKey $keys/legacy_rsa" 'HostKeyAlgorithms ssh-rsa' \
    'KexAlgorithms diffie-hellman-group1-sha1' 'Ciphers 3des-cbc' 'MACs hmac-sha1'

/usr/sbin/sshd -D -e -f /etc/friki-sshd/modern.conf &
/usr/sbin/sshd -D -e -f /etc/friki-sshd/jump.conf &
exec /usr/sbin/sshd -D -e -f /etc/friki-sshd/legacy.conf
