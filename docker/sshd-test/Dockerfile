# OpenSSH de pruebas para FrikiTerm. Un contenedor, dos sshd:
#   2222: configuración moderna (solo algoritmos seguros, Ed25519, contraseña y clave pública).
#   2224: como 2222 pero solo en 127.0.0.1 del contenedor (no publicado): destino de ProxyJump.
#   2230-2234: variantes con una sola familia débil (kex, cifrado, MAC, host key) y una muy antigua.
#   2223: solo algoritmos heredados que OpenSSH aún admite. El cliente seguro debe negarse a negociarlos.
# La base va fijada por tag y por digest. Se baja del espejo de Google: Docker Hub limita y a
# veces rechaza las descargas anónimas desde los runners de CI (el digest garantiza la misma imagen).
FROM mirror.gcr.io/library/debian:bookworm-20260202-slim@sha256:98f4b71de414932439ac6ac690d7060df1f27161073c5036a7553723881bffbe

RUN apt-get update \
 && apt-get install -y --no-install-recommends openssh-server lrzsz xauth bash \
 && rm -rf /var/lib/apt/lists/* \
 && useradd --create-home --shell /bin/sh friki \
  && useradd --create-home --shell /bin/sh frikicert \
 && install -d -m 700 -o friki -g friki /home/friki/.ssh \
 && install -d -m 755 /run/sshd /etc/friki-sshd/keys \
  && touch /etc/friki-sshd/user_ca.pub

COPY sshd_config.modern /etc/friki-sshd/modern.conf
COPY sshd_config.legacy /etc/friki-sshd/legacy.conf
COPY sshd_config.jump /etc/friki-sshd/jump.conf
COPY entrypoint.sh /usr/local/bin/entrypoint.sh
RUN chmod 755 /usr/local/bin/entrypoint.sh

EXPOSE 2222 2223 2230 2231 2232 2233 2234
ENTRYPOINT ["/usr/local/bin/entrypoint.sh"]
