// Comandos típicos de consulta para Linux: ninguno cambia nada. Se copian a los snippets del usuario.
import type { Snippet } from "./types";
import { t } from "./i18n.svelte";

const PRESETS: Record<string, string> = {
  disk: "df -h",
  folders: "du -xhd1 . 2>/dev/null | sort -rh | head -20",
  memory: "free -h",
  cpu: "ps aux --sort=-%cpu | head -15",
  ports: "ss -tulpn",
  failed: "systemctl --failed",
  errors: "journalctl -p err -b --since today",
  live: "journalctl -f -n 50",
  logins: "last -n 20 2>/dev/null || journalctl -u ssh -u sshd -n 20 -g Accepted",
  network: "ip -br addr; ip route",
  containers: "if command -v docker >/dev/null; then docker ps -a; else podman ps -a; fi",
};

/** Los que el usuario aún no tiene, por nombre. */
export function missingPresets(have: readonly Snippet[]): Snippet[] {
  const names = new Set(have.map((s) => s.name.trim()));
  return Object.entries(PRESETS)
    .map(([k, command]) => ({ name: t(`snippets.preset.${k}`), command }))
    .filter((s) => !names.has(s.name));
}
