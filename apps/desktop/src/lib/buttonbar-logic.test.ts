import { describe, expect, test } from "vitest";
import type { ButtonBar, SessionConfig } from "./types";
import type { Leaf } from "./state.svelte";
import { buttonBytes, buttonTargets, pickBar, sessionBar, unescapeText, validateButtonBars, MAX_BUTTONS, MAX_BARS } from "./buttonbar-logic";

const dec = (b: Uint8Array | null) => (b ? new TextDecoder().decode(b) : null);
const btn = (label: string, snippet: string, newline = true) => ({ label, snippet, newline });

describe("validateButtonBars", () => {
  test("acepta una lista válida y la vacía", () => {
    expect(validateButtonBars([])).toBeNull();
    expect(validateButtonBars([{ name: "sistema", buttons: [btn("Uptime", "uptime")] }])).toBeNull();
  });

  test("rechaza nombres vacíos, duplicados y etiquetas o snippets vacíos", () => {
    expect(validateButtonBars([{ name: " ", buttons: [] }])).toMatch(/nombre/);
    expect(validateButtonBars([{ name: "a", buttons: [] }, { name: " a ", buttons: [] }])).toMatch(/duplicado/);
    expect(validateButtonBars([{ name: "a", buttons: [btn(" ", "x")] }])).toMatch(/sin etiqueta/);
    expect(validateButtonBars([{ name: "a", buttons: [btn("x", "")] }])).toMatch(/snippet o un texto/);
  });

  test("respeta los límites de longitud y de cuenta (mismos que Rust)", () => {
    expect(validateButtonBars([{ name: "a".repeat(64), buttons: [] }])).toBeNull();
    expect(validateButtonBars([{ name: "a".repeat(65), buttons: [] }])).not.toBeNull();
    expect(validateButtonBars([{ name: "a\nb", buttons: [] }])).not.toBeNull();
    const muchos = Array.from({ length: MAX_BUTTONS + 1 }, (_, i) => btn(`b${i}`, "x", false));
    expect(validateButtonBars([{ name: "a", buttons: muchos }])).toMatch(/Demasiados botones/);
    const muchas: ButtonBar[] = Array.from({ length: MAX_BARS + 1 }, (_, i) => ({ name: `b${i}`, buttons: [] }));
    expect(validateButtonBars(muchas)).toMatch(/Demasiadas barras/);
  });
});

describe("buttonBytes", () => {
  const snippets = [{ name: "uptime", command: "uptime" }];

  test("envía el snippet con o sin Enter según el botón", () => {
    expect(dec(buttonBytes(btn("U", "uptime", true), snippets))).toBe("uptime\r");
    expect(dec(buttonBytes(btn("U", "uptime", false), snippets))).toBe("uptime");
  });

  test("un snippet inexistente no produce bytes", () => {
    expect(buttonBytes(btn("X", "borrado"), snippets)).toBeNull();
  });
});

describe("buttonTargets", () => {
  const leaf = (id: number, state: "open" | "closed" = "open"): Leaf =>
    ({
      kind: "leaf",
      id,
      title: `p${id}`,
      target: { kind: "local" },
      status: state === "open" ? { state: "open", negotiated: null, warnings: [] } : { state: "closed", text: "" },
      log: null,
    }) as unknown as Leaf;

  test("sin difusión solo va al panel activo", () => {
    expect(buttonTargets([leaf(1), leaf(2)], 1, false)).toEqual([1]);
  });

  test("con difusión va al activo y a los demás paneles abiertos", () => {
    expect(buttonTargets([leaf(1), leaf(2), leaf(3, "closed")], 2, true)).toEqual([2, 1]);
  });

  test("un panel activo cerrado o inexistente no recibe nada", () => {
    expect(buttonTargets([leaf(1, "closed")], 1, true)).toEqual([]);
    expect(buttonTargets([leaf(1)], 9, false)).toEqual([]);
  });
});

test("pickBar recuerda la última barra o usa la primera", () => {
  const bars: ButtonBar[] = [{ name: "a", buttons: [] }, { name: "b", buttons: [] }];
  expect(pickBar(bars, "b")?.name).toBe("b");
  expect(pickBar(bars, "gone")?.name).toBe("a");
  expect(pickBar([], "a")).toBeNull();
});

test("pickBar: elección de la pestaña, luego la del host, luego la última", () => {
  const bars: ButtonBar[] = [{ name: "a", buttons: [] }, { name: "b", buttons: [] }, { name: "c", buttons: [] }];
  expect(pickBar(bars, "c", "b", "a")?.name).toBe("c");
  expect(pickBar(bars, undefined, "b", "a")?.name).toBe("b");
  expect(pickBar(bars, null, "borrada", "a")?.name).toBe("a");
});

test("sessionBar lee la barra del host guardado o de la conexión rápida", () => {
  const h = (name: string, button_bar?: string | null) => ({ name, button_bar }) as SessionConfig;
  const hosts = [h("web", "sistema"), h("db")];
  expect(sessionBar({ kind: "saved", name: "web" }, hosts)).toBe("sistema");
  expect(sessionBar({ kind: "saved", name: "db" }, hosts)).toBeNull();
  expect(sessionBar({ kind: "saved", name: "borrado" }, hosts)).toBeNull();
  expect(sessionBar({ kind: "quick", spec: h("x", "red") }, hosts)).toBe("red");
  expect(sessionBar({ kind: "local" }, hosts)).toBeNull();
});

test("unescapeText: escapes admitidos y mal formados", () => {
  expect(unescapeText("ls -la")).toBe("ls -la");
  expect(unescapeText("a\\rb\\nc\\td")).toBe("a\rb\nc\td");
  expect(unescapeText("\\x03")).toBe("\x03");
  expect(unescapeText("\\e[A")).toBe("\x1b[A");
  expect(unescapeText("C:\\\\tmp")).toBe("C:\\tmp");
  expect(unescapeText("\\q")).toBeNull();
  expect(unescapeText("\\x3")).toBeNull();
  expect(unescapeText("fin\\")).toBeNull();
});

test("botón con texto propio: bytes, validación y prioridad del snippet", () => {
  const t = (text: string, newline = false) => ({ label: "t", snippet: "", text, newline });
  expect(dec(buttonBytes(t("\\x03"), []))).toBe("\x03");
  expect(dec(buttonBytes(t("df -h", true), []))).toBe("df -h\r");
  expect(buttonBytes(t("\\q"), [])).toBeNull();
  expect(buttonBytes(t(""), [])).toBeNull();
  // Con snippet elegido, el texto se ignora.
  expect(dec(buttonBytes({ ...t("ignorado"), snippet: "up" }, [{ name: "up", command: "uptime" } as any]))).toBe("uptime");
  const bar = (b: ReturnType<typeof t>) => [{ name: "a", buttons: [b] }];
  expect(validateButtonBars(bar(t("\\x03")))).toBeNull();
  expect(validateButtonBars(bar(t("")))).toMatch(/snippet o un texto/);
  expect(validateButtonBars(bar(t("\\q")))).toMatch(/Escape no válido/);
  expect(validateButtonBars(bar(t("x".repeat(1025))))).toMatch(/demasiado largo/);
});
