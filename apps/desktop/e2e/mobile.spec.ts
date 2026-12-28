import type { Page } from "@playwright/test";
import { calls, expect, test } from "./fixtures";

// Pantalla de móvil (Android): ninguna vista puede salirse por la derecha.
test.use({ viewport: { width: 360, height: 780 }, hasTouch: true });

/** Elementos visibles que sobresalen del viewport, salvo los que viven dentro de un contenedor con scroll horizontal propio. */
async function overflowing(page: Page): Promise<string[]> {
  return page.evaluate(() => {
    const vw = document.documentElement.clientWidth;
    const scrollsX = (el: Element | null): boolean => {
      for (let p = el?.parentElement; p; p = p.parentElement) {
        const ox = getComputedStyle(p).overflowX;
        if ((ox === "auto" || ox === "scroll") && p.scrollWidth > p.clientWidth && p !== document.querySelector("main")) return true;
      }
      return false;
    };
    const out: string[] = [];
    for (const el of document.querySelectorAll("body *")) {
      const r = el.getBoundingClientRect();
      if (r.width === 0 || r.height === 0 || r.right <= vw + 1) continue;
      if (getComputedStyle(el).visibility === "hidden" || scrollsX(el)) continue;
      const label = el.getAttribute("aria-label") ?? el.textContent?.trim().slice(0, 30) ?? "";
      out.push(`${el.tagName.toLowerCase()}.${[...el.classList].join(".")} «${label}» right=${Math.round(r.right)}`);
    }
    return out.slice(0, 12);
  });
}

const VIEWS = ["Hosts", "Terminal", "Ficheros", "Llavero", "Snippets", "Redirecciones", "Ajustes"];

for (const view of VIEWS) {
  test(`móvil: la vista ${view} cabe en 360 px`, async ({ page }) => {
    await page.goto("/");
    await page.getByRole("navigation", { name: "Principal" }).getByRole("button", { name: view }).click();
    await page.waitForTimeout(300);
    expect(await overflowing(page)).toEqual([]);
    // La cabecera no se aplasta: si su texto ocupa dos líneas, lo de debajo lo taparía.
    const squashed = await page.$$eval(".view-head", (hs) =>
      hs.filter((h) => h.scrollHeight > h.clientHeight + 1).map((h) => h.textContent?.trim().slice(0, 30)));
    expect(squashed).toEqual([]);
  });
}

test("móvil: teclas extra en el terminal, con Ctrl fijado y sin dividir paneles", async ({ page }) => {
  await page.goto("/");
  await page.getByTitle("Conectar a web-01").click();
  await expect(page.getByText("Conectado").first()).toBeVisible();
  await expect(page.getByRole("button", { name: "Dividir a la derecha" })).toBeHidden();
  expect(await overflowing(page)).toEqual([]);
  const keys = page.getByRole("toolbar", { name: "Teclas extra" });
  await keys.getByRole("button", { name: "Flecha arriba" }).click();
  await keys.getByRole("button", { name: "Escribir |" }).click();
  await keys.getByRole("button", { name: "Ctrl" }).click();
  await expect(keys.getByRole("button", { name: "Ctrl" })).toHaveAttribute("aria-pressed", "true");
  await page.keyboard.type("c");
  await expect(keys.getByRole("button", { name: "Ctrl" })).toHaveAttribute("aria-pressed", "false");
  await page.keyboard.type("x");
  const sent = (await calls(page, "term_write")).map((c) => String.fromCharCode(...c.args.data));
  expect(sent).toEqual(["\x1b[A", "|", "\x03", "x"]);
});

test.describe("Android", () => {
  test.use({ userAgent: "Mozilla/5.0 (Linux; Android 15; Pixel) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/158.0 Mobile Safari/537.36" });

  test("sin importar ~/.ssh/config, sin protocolo serie y sin «Mostrar» del registro", async ({ page }) => {
    await page.goto("/");
    await expect(page.getByRole("heading", { name: "Hosts", exact: true })).toBeVisible();
    await expect(page.getByRole("button", { name: /Importar/ })).toHaveCount(0);
    await expect(page.getByRole("combobox", { name: "Importar de otra aplicación" })).toHaveCount(0);
    await page.getByRole("button", { name: "Nuevo host" }).first().click();
    const options = await page.getByRole("combobox", { name: "Protocolo" }).locator("option").allTextContents();
    expect(options).toContain("SSH");
    expect(options).not.toContain("Puerto serie");
    await page.getByRole("button", { name: "Cancelar" }).click();
    await page.getByTitle("Conectar a web-01").click();
    await expect(page.getByText("Conectado").first()).toBeVisible();
    await page.getByRole("button", { name: "Grabar sesión" }).click();
    await expect(page.locator(".rec")).toBeVisible();
    await expect(page.getByRole("button", { name: /^Mostrar/ })).toHaveCount(0);
  });

  test("SFTP en la navegación y en el menú del host", async ({ page }) => {
    await page.goto("/");
    await expect(page.getByRole("navigation", { name: "Principal" }).getByRole("button", { name: "Ficheros", exact: true })).toBeVisible();
    await page.getByText("web-01").first().click({ button: "right" });
    await expect(page.getByRole("menuitem", { name: "Abrir SFTP" })).toBeVisible();
  });

  test("SFTP: dónde se guardan los ficheros se ve en pantalla, no solo en el title", async ({ page }) => {
    await page.goto("/");
    await page.getByRole("navigation", { name: "Principal" }).getByRole("button", { name: "Ficheros", exact: true }).click();
    const local = page.getByRole("region", { name: "Local" });
    await expect(local.getByText(/En Android los ficheros se guardan en \/home\/e2e\/Documents/)).toBeVisible();
    await expect(local.getByRole("button", { name: "Elegir carpeta local" })).toBeDisabled();
  });
});

test("móvil: un toque sobre una URL del terminal la abre", async ({ page }) => {
  await page.goto("/");
  await page.getByTitle("Conectar a web-01").click();
  await expect(page.locator(".xterm-rows")).toContainText("https://example.com/doc");
  const screen = page.locator(".xterm-screen").first();
  const box = (await screen.boundingBox())!;
  const cols = await page.evaluate(() => Number(document.querySelector(".pane .dims, .dims")?.textContent?.split("×")[0]) || 0);
  // «hola » ocupa 5 columnas: la URL empieza en la 6.ª; se toca la 8.ª de la primera fila.
  const cell = cols ? box.width / cols : 8;
  await page.touchscreen.tap(box.x + cell * 7.5, box.y + 6);
  await expect.poll(async () => (await calls(page, "open_url")).map((c) => c.args.url)).toEqual(["https://example.com/doc"]);
});
