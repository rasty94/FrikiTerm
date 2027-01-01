import { calls, expect, test } from "./fixtures";

test.beforeEach(async ({ page }) => {
  await page.goto("/");
});

const nav = (page: any, name: string) => page.getByRole("navigation", { name: "Principal" }).getByRole("button", { name });
const openWeb = async (page: any) => {
  await page.getByTitle("Conectar a web-01").click();
  await expect(page.getByText("Conectado").first()).toBeVisible();
};
const paste = (page: any, text: string) =>
  page.locator(".xterm-helper-textarea").evaluate((el: Element, text: string) => {
    const data = new DataTransfer();
    data.setData("text/plain", text);
    el.dispatchEvent(new ClipboardEvent("paste", { clipboardData: data, bubbles: true, cancelable: true }));
  }, text);
const written = async (page: any) =>
  (await calls(page, "term_write")).map((c) => String.fromCharCode(...Object.values<number>(c.args.data))).join("");

test("pegar: sin ESC, y confirma los saltos y los caracteres de control", async ({ page }) => {
  await openWeb(page);

  await paste(page, "echo a\x1b[201~b\x9bc");
  await expect.poll(() => written(page)).toBe("echo a[201~bc");

  // Sin bracketed paste, hasta un salto final ejecuta: se pregunta.
  await paste(page, "ls\n");
  const dialog = page.getByRole("alertdialog").or(page.getByRole("dialog"));
  await expect(dialog).toContainText("ls");
  await dialog.getByRole("button", { name: "Cancelar" }).click();
  await expect(dialog).toHaveCount(0);

  await paste(page, "x\x03");
  await expect(dialog).toContainText("caracteres de control");
  await dialog.getByRole("button", { name: "Cancelar" }).click();
  expect(await written(page)).toBe("echo a[201~bc");
});

test("sftp: renombrar o transferir no pisa sin preguntar", async ({ page }) => {
  await nav(page, "Ficheros").click();
  await page.getByRole("combobox", { name: "Host remoto" }).selectOption("web-01");
  const remote = page.getByRole("region", { name: "Remoto · web-01" });
  const dialog = page.getByRole("alertdialog").or(page.getByRole("dialog")).filter({ hasText: "ya existe" });

  // Aparece en el servidor después de listar: el panel no lo sabe.
  await page.evaluate(() => (window as any).__TAURI_INTERNALS__.invoke("e2e_remote_add", { path: "/", name: "notas.txt" }));
  const local = page.getByRole("region", { name: "Local" });
  await local.getByRole("row", { name: /notas\.txt/ }).click();
  await local.getByRole("button", { name: "Subir al host" }).click();
  await expect(dialog).toContainText("notas.txt");
  await dialog.getByRole("button", { name: "Cancelar" }).click();
  expect(await calls(page, "xfer_enqueue")).toHaveLength(0);

  await remote.getByRole("row", { name: /leeme\.md/ }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Renombrar" }).click();
  await page.getByRole("textbox").fill("notas.txt");
  await page.keyboard.press("Enter");
  await expect(dialog).toContainText("notas.txt");
  expect(await calls(page, "fs_rename")).toHaveLength(0);
  await dialog.getByRole("button", { name: "Sobrescribir" }).click();
  await expect.poll(async () => (await calls(page, "fs_rename")).length).toBe(1);
});

test("sftp: desconectar una conexión de un terminal la deja en la lista", async ({ page }) => {
  await openWeb(page);
  await page.evaluate(() => { (window as any).__connShared = true; });
  await nav(page, "Ficheros").click();
  const select = page.getByRole("combobox", { name: "Host remoto" });
  await select.selectOption("c:1");
  await page.getByRole("button", { name: "Desconectar" }).click();
  await expect(select).toHaveValue("");
  await expect(select.locator('option[value="c:1"]')).toHaveCount(1);
});

test("el diálogo interactivo dice qué host pregunta", async ({ page }) => {
  await page.evaluate(() =>
    (window as any).__mock.emitApp({ type: "prompt", id: 5, prompt: { kind: "kbdInteractive", host: "db-01.example", name: "", instructions: "", prompts: [{ text: "Código:", echo: false }] } }),
  );
  await expect(page.getByRole("dialog")).toContainText("db-01.example");
});

test("las sesiones ilegibles se avisan una sola vez", async ({ page }) => {
  await page.evaluate(() => { (window as any).__skipped = ["rota.toml: error de sintaxis"]; });
  const aviso = page.getByText("rota.toml");
  const recargar = async () => {
    await nav(page, "Ajustes").click();
    await nav(page, "Hosts").click();
  };
  await recargar();
  await expect(aviso).toHaveCount(1);
  await recargar();
  await expect.poll(async () => (await calls(page, "hosts_list")).length).toBeGreaterThan(2);
  await expect(aviso).toHaveCount(1);
});

test("un diálogo que llega mientras se teclea en un terminal no recibe esas teclas", async ({ page }) => {
  await openWeb(page);
  await page.locator(".xterm-helper-textarea").pressSequentially("sudo ls");
  await page.evaluate(() =>
    (window as any).__mock.emitApp({ type: "prompt", id: 7, prompt: { kind: "password", user: "ana", host: "otro.example", port: 22 } }),
  );
  const dialog = page.getByRole("dialog");
  await expect(dialog).toBeFocused();
  await page.keyboard.type("secreto");
  await page.keyboard.press("Enter");
  await expect(dialog.locator('input[type="password"]')).toHaveValue("");
  expect(await calls(page, "prompt_answer")).toHaveLength(0);
  // Sigue siendo accesible con teclado.
  await page.keyboard.press("Tab");
  await expect(dialog.locator('input[type="password"]')).toBeFocused();
});

test("la salida pintada se confirma al backend", async ({ page }) => {
  await openWeb(page);
  await page.evaluate(() => (window as any).__mock.emitOutput(200_000));
  await expect.poll(async () => (await calls(page, "term_ack")).reduce((n: number, c: any) => n + c.args.bytes, 0)).toBeGreaterThanOrEqual(200_000);
});

test("la salida pintada antes de conocer el id también se confirma", async ({ page }) => {
  await page.evaluate(() => { (window as any).__earlyOutput = 200_000; });
  await openWeb(page);
  await expect.poll(async () => (await calls(page, "term_ack")).reduce((n: number, c: any) => n + c.args.bytes, 0)).toBeGreaterThanOrEqual(200_000);
});

test("olvidar la clave guardada: enseña la huella, avisa y no confirma con Intro", async ({ page }) => {
  const forget = async () => {
    await page.getByTitle("Conectar a web-01").click({ button: "right" });
    await page.getByRole("menuitem", { name: "Olvidar la clave guardada…" }).click();
  };
  const dialog = page.getByRole("alertdialog");
  await forget();
  await expect(dialog).toContainText("SHA256:guardada");
  await expect(dialog).toContainText("suplantación");
  await expect(dialog.getByRole("button", { name: "Cancelar" })).toBeFocused();
  await page.keyboard.press("Enter");
  await expect(dialog).toHaveCount(0);
  expect(await calls(page, "host_keys_forget")).toHaveLength(0);
  await forget();
  await dialog.getByRole("button", { name: "Olvidar clave" }).click();
  await expect.poll(async () => (await calls(page, "host_keys_forget")).length).toBe(1);
  expect(await calls(page, "term_open")).toHaveLength(0);
});
