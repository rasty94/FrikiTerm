import { expect, test } from "vitest";
import { byAddress, fillFrom, parsePorts, savedAs } from "./lan";
import { defaultSession } from "./session";
import type { LanFound } from "./types";

const f = (o: Partial<LanFound> = {}): LanFound => ({ ip: "192.168.1.10", port: 22, protocol: "ssh", name: "nas.lan", software: null, ...o });

test("puertos escritos a mano", () => {
  expect(parsePorts("22, 2222 22")).toEqual([22, 2222]);
  expect(parsePorts(" ")).toEqual([]);
  for (const bad of ["22,x", "0", "65536", "22-25", "1e3"]) expect(parsePorts(bad), bad).toBeNull();
});

test("orden por dirección, no alfabético", () => {
  const l = [f({ ip: "192.168.1.100" }), f({ ip: "192.168.1.9", port: 2222 }), f({ ip: "192.168.1.9" })].sort(byAddress);
  expect(l.map((x) => `${x.ip}:${x.port}`)).toEqual(["192.168.1.9:22", "192.168.1.9:2222", "192.168.1.100:22"]);
});

test("reconoce el host guardado por IP o por nombre, en el mismo puerto", () => {
  const h = defaultSession({ name: "mi-nas", host: "NAS.lan" });
  expect(savedAs(f(), [h])).toBe("mi-nas");
  expect(savedAs(f({ port: 2222 }), [h])).toBeNull();
  expect(savedAs(f({ name: null }), [h])).toBeNull();
});

test("al elegir no pisa el nombre ni conserva la MAC de otro equipo", () => {
  const nuevo = defaultSession({ name: "", host: "" });
  expect(fillFrom(f(), "00:11:22:33:44:55", nuevo)).toEqual({ host: "192.168.1.10", port: 22, protocol: "ssh", name: "nas", mac: "00:11:22:33:44:55" });
  const otro = defaultSession({ name: "mío", host: "192.168.1.3", mac: "00:00:00:00:00:01" });
  expect(fillFrom(f(), null, otro)).toMatchObject({ name: "mío", mac: null });
  expect(fillFrom(f({ ip: "192.168.1.3" }), null, otro).mac).toBe("00:00:00:00:00:01");
});
