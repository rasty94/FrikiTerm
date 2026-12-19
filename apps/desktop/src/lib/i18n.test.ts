import { afterEach, describe, expect, it, vi } from "vitest";
import {
  dicts,
  flatten,
  interpolate,
  lang,
  resolveLang,
  setLangPref,
  t,
} from "./i18n.svelte";

afterEach(() => {
  setLangPref("auto");
  vi.unstubAllGlobals();
});

describe("resolveLang", () => {
  it("automático: es* → español, el resto → inglés", () => {
    expect(resolveLang("auto", "es-ES")).toBe("es");
    expect(resolveLang("auto", "en-US")).toBe("en");
    expect(resolveLang("auto", "fr-FR")).toBe("en");
    expect(resolveLang("auto", undefined)).toBe("en");
  });
  it("la preferencia explícita manda sobre el navegador", () => {
    expect(resolveLang("en", "es-ES")).toBe("en");
    expect(resolveLang("es", "fr-FR")).toBe("es");
    expect(resolveLang("xx", "es-ES")).toBe("es");
  });
});

describe("t", () => {
  it("cambia al instante con el idioma y fija <html lang>", () => {
    vi.stubGlobal("document", { documentElement: { lang: "" } }); // vitest corre en node, sin DOM
    setLangPref("es");
    expect(t("settings.title")).toBe("Ajustes");
    expect(document.documentElement.lang).toBe("es");
    setLangPref("en");
    expect(lang()).toBe("en");
    expect(t("settings.title")).toBe("Settings");
    expect(document.documentElement.lang).toBe("en");
  });
  it("interpola {nombre} y deja los marcadores sin valor", () => {
    expect(interpolate("a {x} b {y}", { x: 3 })).toBe("a 3 b {y}");
    setLangPref("en");
    expect(t("settings.terminal.unitPx", { min: 8, max: 32 })).toBe("8–32 px");
  });
  it("clave ausente en inglés: usa el español y avisa; ausente en ambos: la clave", () => {
    const warn = vi.spyOn(console, "warn").mockImplementation(() => {});
    dicts.es["prueba.soloEs"] = "Solo español";
    setLangPref("en");
    expect(t("prueba.soloEs")).toBe("Solo español");
    expect(warn).toHaveBeenCalledOnce();
    expect(t("prueba.nada")).toBe("prueba.nada");
    delete dicts.es["prueba.soloEs"];
    warn.mockRestore();
  });
});

describe("diccionarios", () => {
  const marcadores = (s: string) =>
    [...s.matchAll(/\{(\w+)\}/g)].map((m) => m[1]).sort();
  it("flatten aplana con el nombre del área", () => {
    expect(flatten("a", { b: { c: "x" }, d: "y" })).toEqual({
      "a.b.c": "x",
      "a.d": "y",
    });
  });
  it('las claves literales del código (t("…")) existen: una errata se vería como la clave', () => {
    const fuentes = import.meta.glob(
      ["../**/*.{ts,svelte}", "!../**/*.test.ts"],
      {
        eager: true,
        query: "?raw",
        import: "default",
      },
    ) as Record<string, string>;
    const faltan: string[] = [];
    let vistas = 0;
    for (const [f, src] of Object.entries(fuentes)) {
      for (const m of src.matchAll(/\bt\(\s*"([\w.]+)"/g)) {
        vistas++;
        if (!(m[1] in dicts.es)) faltan.push(`${f}: ${m[1]}`);
      }
    }
    expect(vistas).toBeGreaterThan(300);
    expect(faltan).toEqual([]);
  });
  it("todas las claves del español existen en inglés, y viceversa, con los mismos marcadores", () => {
    const { es, en } = dicts;
    expect(Object.keys(en).sort()).toEqual(Object.keys(es).sort());
    for (const k of Object.keys(es))
      expect(marcadores(en[k]), k).toEqual(marcadores(es[k]));
  });
});
