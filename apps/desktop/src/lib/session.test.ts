import { expect, test } from "vitest";
import { parseQuickSpec } from "./session";

test("parseQuickSpec acepta usuario@host:puerto con partes opcionales", () => {
  expect(parseQuickSpec("ana@srv.lan:2222")).toEqual({ user: "ana", host: "srv.lan", port: 2222, protocol: "ssh" });
  expect(parseQuickSpec("srv")).toEqual({ user: null, host: "srv", port: 22, protocol: "ssh" });
});

test("parseQuickSpec reconoce rdp:// con puerto 3389 y usuario con dominio", () => {
  expect(parseQuickSpec("rdp://pc")).toEqual({ user: null, host: "pc", port: 3389, protocol: "rdp" });
  expect(parseQuickSpec("RDP://CORP\\ana@10.0.0.5:3390")).toEqual({ user: "CORP\\ana", host: "10.0.0.5", port: 3390, protocol: "rdp" });
  expect(parseQuickSpec("rdp://")).toBeNull();
  expect(parseQuickSpec("rdp://a@b:0")).toBeNull();
});

test("parseQuickSpec rechaza entradas no válidas", () => {
  expect(parseQuickSpec("")).toBeNull();
  expect(parseQuickSpec("a@b:70000")).toBeNull();
  expect(parseQuickSpec("a@@b")).toBeNull();
});
