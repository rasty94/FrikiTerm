import { afterEach, describe, expect, it } from "vitest";
import { setLangPref } from "./i18n.svelte";
import { validateSnippets } from "./snippet-logic";
import { validateForward } from "./forward-logic";
import { validateManual } from "./otp-logic";
import { SHORTCUTS } from "./shortcuts";

afterEach(() => setLangPref("es"));

describe("textos de lib en inglés", () => {
  it("validadores", () => {
    setLangPref("en");
    expect(validateSnippets([{ name: "", command: "x" }])).toBe("All snippets need a name");
    expect(validateSnippets([{ name: "a", command: " " }])).toBe("The snippet “a” is empty");
    expect(validateForward({ kind: "local", bind: "!", port: "1", host: "", hostPort: "" })).toEqual({ ok: false, error: "Invalid listen address" });
    expect(validateManual({ label: "", issuer: "", secret: "", digits: 6, period: 30, algorithm: "sha1" })).toBe("The label must be between 1 and 64 characters");
  });
  it("etiquetas de atajos siguen al idioma", () => {
    setLangPref("en");
    expect(SHORTCUTS[0].label).toBe("New tab (quick connect)");
    setLangPref("es");
    expect(SHORTCUTS[0].label).toBe("Nueva pestaña (conexión rápida)");
  });
});
