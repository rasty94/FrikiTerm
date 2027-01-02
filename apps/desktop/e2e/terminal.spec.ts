import { calls, expect, shot, test } from "./fixtures";

test.beforeEach(async ({ page }) => {
  await page.goto("/");
});

const plus = (page: any) => page.getByRole("button", { name: "Nueva pestaña" });
const openWeb = async (page: any) => {
  await page.getByTitle("Conectar a web-01").click();
  await expect(page.getByText("Conectado").first()).toBeVisible();
};

test("menú «+»: terminal local, conexión rápida con historial y hosts con búsqueda", async ({ page }) => {
  await page.getByRole("navigation", { name: "Principal" }).getByRole("button", { name: "Terminal" }).click();
  await plus(page).click();
  const menu = page.getByRole("dialog", { name: "Nueva pestaña" });
  await expect(menu.getByRole("button", { name: "Terminal local" })).toBeVisible();
  await expect(menu.getByRole("list", { name: "Hosts guardados" }).getByRole("button")).toHaveCount(4);
  await menu.getByRole("searchbox", { name: "Buscar host guardado" }).fill("web");
  await expect(menu.getByRole("list", { name: "Hosts guardados" }).getByRole("button")).toHaveCount(2);

  await menu.getByRole("button", { name: "Terminal local" }).click();
  await expect(menu).toHaveCount(0);
  expect((await calls(page, "term_open"))[0].args.target).toEqual({ kind: "local" });

  await plus(page).click();
  await page.getByLabel("Conexión rápida (usuario@host:puerto)").fill("ana@box:2200");
  await page.keyboard.press("Enter");
  const t = (await calls(page, "term_open"))[1].args.target;
  expect(t.kind).toBe("quick");
  expect([t.spec.user, t.spec.host, t.spec.port]).toEqual(["ana", "box", 2200]);

  await plus(page).click();
  await expect(page.getByRole("button", { name: "ana@box:2200" })).toBeVisible();
  await page.getByRole("button", { name: "web-02", exact: false }).first().click();
  expect((await calls(page, "term_open"))[2].args.target).toEqual({ kind: "saved", name: "web-02" });
});

test("conexión rápida con rdp:// abre RDP sin host guardado y no pasa por term_open", async ({ page }) => {
  await page.getByRole("navigation", { name: "Principal" }).getByRole("button", { name: "Terminal" }).click();
  await plus(page).click();
  await page.getByLabel("Conexión rápida (usuario@host:puerto)").fill("rdp://CORP\\ana@pc-win");
  await page.keyboard.press("Enter");
  const a = (await calls(page, "rdp_open"))[0].args;
  expect(a.quick).toEqual({ host: "pc-win", port: 3389, user: "CORP\\ana" });
  expect(await calls(page, "term_open")).toHaveLength(0);
});

test("enviar a todos: refleja la entrada en los paneles abiertos y se puede apagar", async ({ page }, info) => {
  await openWeb(page);
  await page.getByRole("button", { name: "Dividir a la derecha" }).click();
  await expect(page.getByText("Conectado")).toHaveCount(2);
  const toggle = page.getByRole("button", { name: "Enviar a todos", exact: true });
  await expect(toggle).toHaveAttribute("aria-pressed", "false");
  await toggle.click();
  await expect(toggle).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator(".badge-bc")).toHaveCount(2);

  const ids = async () => new Set((await calls(page, "term_write")).map((c) => c.args.id));
  await page.locator(".xterm-helper-textarea").last().focus();
  await page.keyboard.type("ls");
  await expect.poll(async () => (await ids()).size).toBe(2);
  await shot(page, "terminal-split-broadcast", info.project.name);

  await toggle.click();
  await expect(page.locator(".badge-bc")).toHaveCount(0);
  await page.locator(".xterm-helper-textarea").last().focus();
  const before = (await calls(page, "term_write")).length;
  await page.keyboard.type("x");
  await expect.poll(async () => (await calls(page, "term_write")).length).toBeGreaterThan(before);
  const after = (await calls(page, "term_write")).slice(before);
  expect(new Set(after.map((c) => c.args.id)).size).toBe(1);
});

test("enviar a todos: atajo de teclado", async ({ page }) => {
  await openWeb(page);
  const toggle = page.getByRole("button", { name: "Enviar a todos", exact: true });
  const mac = await page.evaluate(() => /Mac/.test(navigator.platform));
  await page.keyboard.press(mac ? "Meta+Shift+KeyB" : "Control+Shift+KeyB");
  await expect(toggle).toHaveAttribute("aria-pressed", "true");
});

test("grabar sesión: REC, ruta y mostrar en el gestor de archivos", async ({ page }) => {
  await openWeb(page);
  await page.getByRole("button", { name: "Grabar sesión" }).click();
  const [start] = await calls(page, "term_log_start");
  await expect(page.locator(".rec")).toBeVisible();
  const path = page.locator(".logpath");
  await expect(path).toContainText("sesion-");
  await page.getByRole("button", { name: /^Mostrar/ }).click();
  expect((await calls(page, "reveal_path"))[0].args.path).toBe(await path.getAttribute("title"));
  expect(start.args.id).toBeGreaterThan(0);
  await page.getByRole("button", { name: "Detener grabación" }).click();
  expect(await calls(page, "term_log_stop")).toHaveLength(1);
  await expect(page.locator(".rec")).toHaveCount(0);
});

test("restaurar: ofrece las pestañas anteriores sin reconectar solo", async ({ page }) => {
  await openWeb(page);
  await page.reload();
  const banner = page.getByRole("region", { name: "Restaurar sesiones anteriores" });
  await expect(banner).toBeVisible();
  expect(await calls(page, "term_open")).toHaveLength(0);
  await banner.getByRole("button", { name: "Restaurar sesiones anteriores" }).click();
  await expect(page.getByRole("tab", { name: /web-01/ })).toBeVisible();
  expect((await calls(page, "term_open"))[0].args.target).toEqual({ kind: "saved", name: "web-01" });
  await expect(banner).toHaveCount(0);
});

test("pestañas: renombrar, duplicar, reordenar y cerrar las demás", async ({ page }) => {
  await openWeb(page);
  await page.getByRole("tab", { name: /web-01/ }).dblclick();
  await page.getByLabel("Nombre de la pestaña").fill("produccion");
  await page.keyboard.press("Enter");
  await expect(page.getByRole("tab", { name: /produccion/ })).toBeVisible();

  await page.getByRole("tab", { name: /produccion/ }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Duplicar pestaña" }).click();
  await expect(page.getByRole("tab")).toHaveCount(2);
  expect((await calls(page, "term_open"))[1].args.target).toEqual({ kind: "saved", name: "web-01" });

  const labels = () => page.getByRole("tab").allTextContents();
  await page.getByRole("tab").nth(1).dragTo(page.getByRole("tab").nth(0));
  await expect.poll(async () => (await labels())[0]).toBe("produccion");

  await page.getByRole("tab").nth(0).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Cerrar las demás" }).click();
  await page.getByRole("button", { name: "Cerrar" }).last().click(); // confirmación
  await expect(page.getByRole("tab")).toHaveCount(1);
  // Cerrar la pestaña cierra su sesión en el backend.
  await expect.poll(async () => (await calls(page, "term_close")).length).toBe(1);
});

test("barra de botones: un botón envía su snippet al panel activo", async ({ page }) => {
  await page.getByRole("navigation", { name: "Principal" }).getByRole("button", { name: "Terminal" }).click();
  await plus(page).click();
  await page.getByRole("dialog", { name: "Nueva pestaña" }).getByRole("button", { name: "Terminal local" }).click();
  await expect(page.getByText("Conectado").first()).toBeVisible();
  const bar = page.getByRole("toolbar", { name: "Barra de botones" });
  await bar.getByRole("button", { name: "Uptime" }).click();
  const writes = await calls(page, "term_write");
  expect(writes.at(-1)!.args.data).toEqual([...new TextEncoder().encode("uptime\r")]);
});

test("barra de botones: el host abre con su barra por defecto", async ({ page }) => {
  await openWeb(page);
  const select = page.getByRole("toolbar", { name: "Barra de botones" }).getByRole("combobox");
  await expect(select).toHaveValue("red");
  // La elección manual manda en esa pestaña.
  await select.selectOption("sistema");
  await expect(select).toHaveValue("sistema");
});

test("barra de botones: un botón con texto propio envía sus escapes", async ({ page }) => {
  await page.getByRole("navigation", { name: "Principal" }).getByRole("button", { name: "Snippets" }).click();
  await page.getByRole("button", { name: "Añadir botón" }).click();
  const row = page.locator(".bbe li.row").last();
  await row.getByLabel("Etiqueta").fill("Cortar");
  await row.getByLabel("Envía").selectOption("");
  await row.getByRole("textbox", { name: "Texto", exact: true }).fill("\\x03");
  await row.getByLabel("Enter").uncheck();
  await page.getByRole("button", { name: "Aplicar cambios" }).click();
  const saved = (await calls(page, "buttonbars_save")).at(-1)!.args.bars[0].buttons.at(-1);
  expect(saved).toMatchObject({ label: "Cortar", snippet: "", text: "\\x03", newline: false });

  await page.getByRole("navigation", { name: "Principal" }).getByRole("button", { name: "Terminal" }).click();
  await plus(page).click();
  await page.getByRole("dialog", { name: "Nueva pestaña" }).getByRole("button", { name: "Terminal local" }).click();
  await expect(page.getByText("Conectado").first()).toBeVisible();
  await page.getByRole("toolbar", { name: "Barra de botones" }).getByRole("button", { name: "Cortar" }).click();
  expect((await calls(page, "term_write")).at(-1)!.args.data).toEqual([3]);
});

test("enlaces: un clic de ratón en una URL del terminal la abre una vez", async ({ page }) => {
  await openWeb(page);
  await expect(page.locator(".xterm-rows")).toContainText("https://example.com/doc");
  const box = (await page.locator(".xterm-screen").first().boundingBox())!;
  const cols = Number((await page.locator(".dims").first().textContent())?.split("×")[0]);
  const x = box.x + (box.width / cols) * 7.5;
  await page.mouse.move(x, box.y + 6);
  await page.waitForTimeout(200); // el addon detecta el enlace al pasar por encima
  await page.mouse.click(x, box.y + 6);
  await expect.poll(async () => (await calls(page, "open_url")).map((c) => c.args.url)).toEqual(["https://example.com/doc"]);
});

test("barra de botones: añadir, editar y quitar sin salir de la terminal", async ({ page }, info) => {
  await openWeb(page);
  const bar = page.getByRole("toolbar", { name: "Barra de botones" });
  await bar.getByRole("combobox").selectOption("sistema");
  const dlg = page.getByRole("dialog", { name: "Editar botones…" });

  await bar.getByRole("button", { name: "Añadir botón…" }).click();
  const label = dlg.getByLabel("Etiqueta").last();
  await expect(label).toBeFocused();
  await label.fill("Memoria");
  await dlg.getByLabel("Envía").last().selectOption("");
  await dlg.getByLabel("Texto", { exact: true }).last().fill("free -h");
  await shot(page, "buttonbar-editor", info.project.name);
  await dlg.getByRole("button", { name: "Aplicar cambios" }).click();
  await expect(dlg).toHaveCount(0);
  await expect(bar.getByRole("combobox")).toHaveValue("sistema");
  await bar.getByRole("button", { name: "Memoria" }).click();
  expect((await calls(page, "term_write")).at(-1)!.args.data).toEqual([...new TextEncoder().encode("free -h\r")]);

  // Escape descarta lo que se haya tocado.
  await bar.getByRole("button", { name: "Memoria" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Editar…" }).click();
  await expect(dlg.getByLabel("Etiqueta").last()).toBeFocused();
  await dlg.getByLabel("Etiqueta").last().fill("Otra");
  await page.keyboard.press("Escape");
  await expect(dlg).toHaveCount(0);
  await expect(bar.getByRole("button", { name: "Otra" })).toHaveCount(0);

  await bar.getByRole("button", { name: "Memoria" }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Quitar" }).click();
  await page.getByRole("alertdialog").getByRole("button", { name: "Quitar" }).click();
  await expect(bar.getByRole("button", { name: "Memoria" })).toHaveCount(0);
  await expect(bar.getByRole("button", { name: "Uptime" })).toBeVisible();
});

test("serie: enviar por Ymodem, ver el avance, cancelar y terminar", async ({ page }) => {
  await page.goto("/");
  await page.evaluate(() => { (window as any).__serial = true; });
  await page.getByTitle("Conectar a web-01").click();
  await expect(page.getByText("Conectado").first()).toBeVisible();
  const emit = (ev: any) => page.evaluate((ev) => (window as any).__mock.emitTerm(ev), ev);
  const send = async () => {
    await page.locator(".term").click({ button: "right" });
    await page.getByRole("menuitem", { name: "Enviar ficheros (Ymodem)…" }).click();
  };
  await send();
  await expect(page.getByText("copia.tar: esperando al equipo…")).toBeVisible();
  expect((await calls(page, "term_send_files"))[0].args).toMatchObject({ ymodem: true, paths: ["/home/e2e/Desktop/copia.tar"] });
  await emit({ type: "sendProgress", file: "copia.tar", percent: 43 });
  await expect(page.getByText("Enviando copia.tar: 43 %")).toBeVisible();
  await page.getByRole("button", { name: "Cancelar" }).click();
  expect(await calls(page, "term_send_cancel")).toHaveLength(1);
  await emit({ type: "sendDone", ok: false, error: null });
  await expect(page.getByText("Enviando copia.tar")).toHaveCount(0);
  await send();
  await emit({ type: "sendDone", ok: true, error: null });
  await expect(page.getByText("Envío terminado")).toBeVisible();
});

test("fuera de serie no se ofrece Xmodem ni Ymodem", async ({ page }) => {
  await page.goto("/");
  await page.getByTitle("Conectar a web-01").click();
  await expect(page.getByText("Conectado").first()).toBeVisible();
  await page.locator(".term").click({ button: "right" });
  await expect(page.getByRole("menuitem", { name: "Pegar" })).toBeVisible();
  await expect(page.getByRole("menuitem", { name: /modem/ })).toHaveCount(0);
});
