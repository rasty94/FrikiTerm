# Ficha del host. Solo lee: nada de aquí puede cambiar el servidor. Lo ejecuta `sh` por la entrada
# estándar, con el usuario de la conexión y sin sudo.
{
export LC_ALL=C
PATH=$PATH:/usr/sbin:/sbin
has() { command -v "$1" >/dev/null 2>&1; }
s() { printf '\n@@%s\n' "$1"; }
T=; has timeout && T='timeout 4'
s id; id -u
s uname; uname -sr
s os; head -c 4096 /etc/os-release 2>/dev/null
s uptime; cat /proc/uptime 2>/dev/null
s load; cat /proc/loadavg 2>/dev/null
s cpus; getconf _NPROCESSORS_ONLN 2>/dev/null
s mem; head -n 60 /proc/meminfo 2>/dev/null
s disk; { $T df -Pkl 2>/dev/null || $T df -Pk 2>/dev/null; } | head -c 32768
s priv; if has sudo; then echo sudo; elif has doas; then echo doas; fi
s pkg
if [ "$(uname -s)" = Linux ]; then
  if has pveversion || has proxmox-backup-manager; then echo apt-full
  elif grep -q '^ID="*opensuse-tumbleweed' /etc/os-release 2>/dev/null; then echo zypper-dup
  else for p in apt dnf yum apk pacman zypper; do has $p && { echo $p; break; }; done
  fi
fi
if has systemctl && [ -d /run/systemd/system ]; then
  s services
  $T systemctl list-units --type=service --state=running,failed --no-legend --no-pager --plain --full 2>/dev/null | head -c 65536
fi
s ports; { if has ss; then $T ss -tln; else $T netstat -tln; fi; } 2>/dev/null | head -c 65536
# `docker` puede ser el envoltorio de Podman. Y `podman ps` crea su almacén la primera vez que lo
# usa un usuario: sin almacén no hay contenedores que enseñar, así que no se llama.
E=
if has docker && ! head -c 300 "$(command -v docker)" | grep -q podman; then E=docker
elif has podman && { [ "$(id -u)" = 0 ] || [ -d "$HOME/.local/share/containers/storage" ]; }; then E=podman
fi
if [ -n "$E" ]; then
  if o=$($T $E ps -a --format '{{.Names}}|{{.State}}|{{.Image}}' 2>&1); then s "$E"; printf '%s\n' "$o" | head -c 65536
  else s "$E-error"; printf '%s\n' "$o" | tail -n 1 | head -c 300
  fi
fi
s end
} </dev/null
