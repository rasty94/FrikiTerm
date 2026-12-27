import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { isMac, rebootCommand, safeName, serviceLog, serviceRestart, sshCommand, updateCommand, whenQuiet } from "./host-tools";

describe("sshCommand", () => {
  const h = { host: "web.example.com", port: 22, user: null, proxy_jump: null };
  it("omite lo que ya es por defecto", () => {
    expect(sshCommand(h)).toBe("ssh web.example.com");
    expect(sshCommand({ ...h, port: 2222, user: "ana", proxy_jump: "salto" })).toBe("ssh -p 2222 -J salto ana@web.example.com");
  });
  it("entrecomilla lo que el shell interpretaría", () => {
    expect(sshCommand({ ...h, host: "a;rm -rf ~" })).toBe("ssh 'a;rm -rf ~'");
    expect(sshCommand({ ...h, user: "o'neil" })).toBe("ssh 'o'\\''neil@web.example.com'");
  });
});

it("isMac", () => {
  expect(isMac("00:11:22:AA:bb:cc") && isMac(" 00-11-22-aa-bb-cc ")).toBe(true);
  for (const bad of ["", "00:11:22:aa:bb", "00:11-22:aa:bb:cc", "zz:11:22:aa:bb:cc"]) expect(isMac(bad), bad).toBe(false);
});

describe("acciones de la ficha", () => {
  const user = { root: false, privilege: "sudo" };
  const root = { root: true, privilege: "" };
  it("nombres que vienen del servidor", () => {
    for (const ok of ["nginx.service", "getty@tty1.service", "a\\x2db.service", "web_1"]) expect(safeName(ok), ok).toBe(true);
    for (const bad of ["", "-f", "a b", "a';reboot", "$(id)", "a\nb", "ñ"]) expect(safeName(bad), bad).toBe(false);
  });
  it("sudo solo si no se es root, y doas donde lo haya", () => {
    expect(serviceRestart(user, "nginx.service")).toBe("sudo systemctl restart 'nginx.service'; systemctl --no-pager status 'nginx.service'");
    expect(serviceLog(root, "x.service")).toBe("journalctl -u 'x.service' -n 100 -f");
    expect(rebootCommand({ root: false, privilege: "doas" })).toBe("doas reboot");
    expect(rebootCommand({ root: false, privilege: "" })).toBe("sudo reboot");
  });
  it("actualiza según el gestor y nunca responde por ti", () => {
    expect(updateCommand({ ...user, pkg: "apt" })).toBe("sudo apt update && sudo apt upgrade");
    expect(updateCommand({ ...root, pkg: "apt-full" })).toBe("apt update && apt full-upgrade");
    expect(updateCommand({ ...user, pkg: null })).toBeNull();
    for (const pkg of ["apt", "apt-full", "dnf", "yum", "apk", "pacman", "zypper", "zypper-dup"]) expect(updateCommand({ ...user, pkg })).not.toMatch(/ -y|--yes|noconfirm/);
  });
});

describe("whenQuiet", () => {
  beforeEach(() => void vi.useFakeTimers());
  afterEach(() => void vi.useRealTimers());
  const mk = () => {
    const send = vi.fn(), giveUp = vi.fn();
    return { send, giveUp, q: whenQuiet(send, giveUp) };
  };
  it("espera a que el servidor calle y escribe una sola vez", () => {
    const { send, giveUp, q } = mk();
    q.output();
    vi.advanceTimersByTime(60_000); // conectando o pidiendo la contraseña: no cuenta
    expect(send).not.toHaveBeenCalled();
    q.opened();
    for (let i = 0; i < 5; i++) {
      vi.advanceTimersByTime(200);
      q.output();
    }
    expect(send).not.toHaveBeenCalled();
    vi.advanceTimersByTime(300);
    q.output();
    vi.advanceTimersByTime(60_000);
    expect(send).toHaveBeenCalledTimes(1);
    expect(giveUp).not.toHaveBeenCalled();
  });
  it("sin texto, o si no calla, renuncia", () => {
    const a = mk();
    a.q.opened();
    vi.advanceTimersByTime(10_000);
    expect([a.send.mock.calls.length, a.giveUp.mock.calls.length]).toEqual([0, 1]);
    const b = mk();
    b.q.opened();
    for (let i = 0; i < 60; i++) {
      b.q.output();
      vi.advanceTimersByTime(200);
    }
    expect([b.send.mock.calls.length, b.giveUp.mock.calls.length]).toEqual([0, 1]);
  });
  it("si la sesión acaba, no hace nada", () => {
    const { send, giveUp, q } = mk();
    q.opened();
    q.output();
    q.stop();
    vi.advanceTimersByTime(60_000);
    expect(send.mock.calls.length + giveUp.mock.calls.length).toBe(0);
  });
});
