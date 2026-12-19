import { afterEach, expect, it } from "vitest";
import { setLangPref, t } from "../lib/i18n.svelte";

afterEach(() => setLangPref("auto"));

it("los componentes se traducen al inglés y al español con parámetros", () => {
  setLangPref("en");
  expect(t("cmpButtonBar.send", { what: "ls" })).toBe("Send “ls”");
  expect(t("cmpHostForm.fwdError", { n: 2, err: "x" })).toBe("Forward 2: x");
  setLangPref("es");
  expect(t("cmpButtonBar.send", { what: "ls" })).toBe("Enviar «ls»");
  expect(t("cmpTransferQueue.active", { n: 3 })).toBe("3 activas");
});
