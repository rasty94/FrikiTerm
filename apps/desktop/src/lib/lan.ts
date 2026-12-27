// Búsqueda en la LAN: puertos escritos a mano y volcado del equipo elegido al formulario.
import { isPort } from "./hostForm";
import type { LanFound, SessionConfig } from "./types";

/** `22, 2222` → [22, 2222]. `null` si algo no es un puerto. */
export function parsePorts(text: string): number[] | null {
  const parts = text.split(/[\s,]+/).filter(Boolean);
  const ports = parts.map((p) => (/^\d+$/.test(p) ? Number(p) : NaN));
  return ports.every(isPort) ? [...new Set(ports)] : null;
}

const num = (ip: string) => ip.split(".").reduce((n, b) => n * 256 + Number(b), 0);
export const byAddress = (a: LanFound, b: LanFound) => num(a.ip) - num(b.ip) || a.port - b.port;

/** El host guardado que ya apunta a ese equipo y puerto. */
export const savedAs = (f: LanFound, hosts: readonly SessionConfig[]): string | null =>
  hosts.find((h) => h.port === f.port && [f.ip, f.name?.toLowerCase()].includes(h.host.trim().toLowerCase()))?.name ?? null;

/** Lo que cambia en el borrador. La MAC de otro equipo no se conserva; el nombre ya escrito, sí. */
export function fillFrom(f: LanFound, mac: string | null, draft: SessionConfig): Partial<SessionConfig> {
  return {
    host: f.ip,
    port: f.port,
    protocol: f.protocol,
    name: draft.name.trim() ? draft.name : (f.name?.split(".")[0] ?? ""),
    mac: mac ?? (draft.host.trim() === f.ip ? draft.mac : null),
  };
}
