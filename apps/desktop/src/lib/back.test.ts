import { describe, expect, it } from "vitest";
import { backAction } from "./back";

describe("backAction", () => {
  it("cierra el diálogo abierto, sea cual sea la vista", () => {
    expect(backAction(true, "hosts")).toBe("closeDialog");
    expect(backAction(true, "terminal")).toBe("closeDialog");
  });
  it("fuera de Hosts, vuelve a Hosts", () => {
    for (const v of ["terminal", "keychain", "snippets", "forwards", "settings"] as const) expect(backAction(false, v)).toBe("goHosts");
  });
  it("en Hosts y sin diálogo, sale", () => {
    expect(backAction(false, "hosts")).toBe("background");
  });
});
