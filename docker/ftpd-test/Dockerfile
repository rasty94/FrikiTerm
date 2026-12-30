# Servidores FTP reales para pruebas. Un paquete por imagen: en Debian se excluyen entre sí.
FROM mirror.gcr.io/library/debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979
ARG PKG
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends openssl $PKG \
 && rm -rf /var/lib/apt/lists/*
RUN useradd -m -s /bin/bash friki && echo 'friki:friki-prueba' | chpasswd \
 && openssl req -x509 -newkey rsa:2048 -nodes -days 3650 -subj /CN=ftp-de-pruebas \
      -keyout /etc/ssl/ftp.key -out /etc/ssl/ftp.crt 2>/dev/null \
 && mkdir -p /etc/ssl/private && cat /etc/ssl/ftp.key /etc/ssl/ftp.crt > /etc/ssl/private/pure-ftpd.pem \
 && chmod 600 /etc/ssl/ftp.key /etc/ssl/private/pure-ftpd.pem \
 && mkdir -p /srv/ftp /var/run/vsftpd/empty /run/proftpd && echo hola > /srv/ftp/publico.txt
COPY arranca.sh /arranca.sh
ENTRYPOINT ["sh", "/arranca.sh"]
