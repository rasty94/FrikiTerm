#!/bin/sh
# arranca.sh <servidor>: los puertos coinciden dentro y fuera del contenedor (modo pasivo).
set -eu
case "$1" in
vsftpd)
    conf() { # nombre puerto pasivo-min; el resto por la entrada
        {
            echo "listen=YES
listen_ipv6=NO
background=NO
local_enable=YES
write_enable=YES
listen_port=$2
pasv_min_port=$3
pasv_max_port=$(($3 + 9))
seccomp_sandbox=NO
rsa_cert_file=/etc/ssl/ftp.crt
rsa_private_key_file=/etc/ssl/ftp.key"
            cat
        } >"/etc/$1.conf"
        vsftpd "/etc/$1.conf" &
    }
    # En claro, con acceso anónimo y corte rápido por inactividad.
    printf 'anonymous_enable=YES\nanon_root=/srv/ftp\nidle_session_timeout=3\n' | conf claro 42121 42130
    # Exige que los datos reanuden la sesión TLS del control.
    printf 'anonymous_enable=NO\nssl_enable=YES\nrequire_ssl_reuse=YES\nforce_local_logins_ssl=YES\nforce_local_data_ssl=YES\n' | conf tls 42221 42230
    printf 'anonymous_enable=NO\nssl_enable=YES\nimplicit_ssl=YES\nrequire_ssl_reuse=NO\n' | conf implicito 42321 42330
    exec sleep infinity # Los servidores cuelgan de las tuberías: `wait` no los ve.
    ;;
proftpd)
    cat >/etc/proftpd/prueba.conf <<'C'
Include /etc/proftpd/modules.conf
ServerType standalone
Port 42421
PassivePorts 42430 42439
UseIPv6 off
User proftpd
Group nogroup
RequireValidShell off
LoadModule mod_tls.c
TLSEngine on
TLSRequired on
TLSRSACertificateFile /etc/ssl/ftp.crt
TLSRSACertificateKeyFile /etc/ssl/ftp.key
<Directory />
  AllowOverwrite on
</Directory>
AllowStoreRestart on
C
    exec proftpd -n -c /etc/proftpd/prueba.conf
    ;;
pure-ftpd)
    exec pure-ftpd -S 42521 -p 42530:42539 -Y 2 -l unix -E -c 10 -C 4
    ;;
esac
