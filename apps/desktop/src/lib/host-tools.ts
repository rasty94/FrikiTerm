// Herramientas de host: textos y comandos que no necesitan backend.
import type { HostInfo, SessionConfig } from "./types";

/** Entrecomilla para un shell POSIX solo si hace falta. */
export const shQuote = (s: string): string => (/^[\w@%+=:,./-]+$/.test(s) ? s : `'${s.replaceAll("'", "'\\''")}'`);

/** Comando `ssh` equivalente al host, sin las partes por defecto. */
export function sshCommand(h: Pick<SessionConfig, "host" | "port" | "user" | "proxy_jump">): string {
  const parts = ["ssh"];
  if (h.port !== 22) parts.push("-p", String(h.port));
  if (h.proxy_jump) parts.push("-J", shQuote(h.proxy_jump));
  parts.push(shQuote(h.user ? `${h.user}@${h.host}` : h.host));
  return parts.join(" ");
}

/** MAC con `:` o `-`; el backend valida lo mismo (`tools::parse_mac`). */
export const isMac = (s: string): boolean => /^[\da-f]{2}([:-])[\da-f]{2}(\1[\da-f]{2}){4}$/i.test(s.trim());

// ---- Acciones de la ficha: comandos que se escriben en una pestaña nueva ----

/** Los nombres vienen del servidor: uno que no cumpla se enseña sin botones. */
export const safeName = (s: string): boolean => /^[A-Za-z0-9@_.:\\][A-Za-z0-9@_.:\\-]*$/.test(s);

const q = (s: string) => `'${s}'`;
type Priv = Pick<HostInfo, "root" | "privilege">;
/** Prefijo de administrador. Sin sudo ni doas se deja `sudo`: el fallo se ve en la terminal. */
const adm = (i: Priv): string => (i.root ? "" : `${i.privilege || "sudo"} `);

export const serviceStatus = (n: string): string => `systemctl --no-pager status ${q(n)}`;
export const serviceLog = (i: Priv, n: string): string => `${adm(i)}journalctl -u ${q(n)} -n 100 -f`;
export const serviceRestart = (i: Priv, n: string): string => `${adm(i)}systemctl restart ${q(n)}; ${serviceStatus(n)}`;

export const containerLog = (engine: string, n: string): string => `${engine} logs --tail 100 -f ${q(n)}`;
export const containerEnter = (engine: string, n: string): string =>
  `${engine} exec -it ${q(n)} sh -c 'command -v bash >/dev/null && exec bash; exec sh'`;
export const containerRestart = (engine: string, n: string): string => `${engine} restart ${q(n)}`;

/** Actualización según el gestor de paquetes, sin `-y`: se confirma en la terminal. */
export function updateCommand(i: Priv & Pick<HostInfo, "pkg">): string | null {
  const a = adm(i);
  switch (i.pkg) {
    case "apt": return `${a}apt update && ${a}apt upgrade`;
    case "apt-full": return `${a}apt update && ${a}apt full-upgrade`;
    case "dnf": case "yum": return `${a}${i.pkg} upgrade`;
    case "apk": return `${a}apk update && ${a}apk upgrade --interactive`;
    case "pacman": return `${a}pacman -Syu`;
    case "zypper": return `${a}zypper update`;
    case "zypper-dup": return `${a}zypper dup`;
    default: return null;
  }
}
export const rebootCommand = (i: Priv): string => `${adm(i)}reboot`;
export const poweroffCommand = (i: Priv): string => `${adm(i)}poweroff`;

export interface Quiet {
  /** La sesión está abierta: desde aquí cuenta el plazo. */
  opened(): void;
  /** Ha llegado texto del servidor. */
  output(): void;
  stop(): void;
}

/** Llama a `send` una vez, cuando el servidor ha dicho algo y lleva `quiet` ms callado (el prompt
 *  ya está). Si no ocurre en `max` ms, llama a `giveUp` y no se escribe nada. */
export function whenQuiet(send: () => void, giveUp: () => void, quiet = 300, max = 10_000): Quiet {
  let open = false, seen = false, done = false;
  let q: ReturnType<typeof setTimeout> | undefined, m: ReturnType<typeof setTimeout> | undefined;
  const stop = () => {
    done = true;
    clearTimeout(q);
    clearTimeout(m);
  };
  const end = (f: () => void) => () => {
    stop();
    f();
  };
  const arm = () => {
    if (done || !open || !seen) return;
    clearTimeout(q);
    q = setTimeout(end(send), quiet);
  };
  return {
    opened() {
      if (done || open) return;
      open = true;
      m = setTimeout(end(giveUp), max);
      arm();
    },
    output() {
      seen = true;
      arm();
    },
    stop,
  };
}
