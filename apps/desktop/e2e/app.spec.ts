import { calls, expect, shot, test } from "./fixtures";

test.beforeEach(async ({ page }) => {
  await page.goto("/");
});

const nav = (page: any, name: string) => page.getByRole("navigation", { name: "Principal" }).getByRole("button", { name });

test("arranque: monta, rail, hosts, carpetas y búsqueda", async ({ page }, info) => {
  const rail = page.getByRole("navigation", { name: "Principal" });
  await expect(rail).toBeVisible();
  for (const n of ["Hosts", "Terminal", "Ficheros", "Llavero", "Snippets", "Redirecciones"]) {
    await expect(nav(page, n)).toBeVisible();
  }
  for (const n of ["web-01", "web-02", "db-01", "router-casa"]) {
    await expect(page.getByTitle(`Conectar a ${n}`)).toBeVisible();
  }
  await expect(page.getByRole("button", { name: /Todos los hosts/ })).toContainText("4");
  await expect(page.getByText("produccion", { exact: false }).first()).toBeVisible();
  await shot(page, "hosts", info.project.name);

  await page.getByRole("searchbox", { name: "Buscar hosts" }).fill("db-");
  await expect(page.getByTitle("Conectar a db-01")).toBeVisible();
  await expect(page.getByTitle("Conectar a web-01")).toHaveCount(0);
  await page.getByRole("searchbox", { name: "Buscar hosts" }).fill("zzz");
  await expect(page.getByText("Sin resultados")).toBeVisible();
});

test("importar de PuTTY o SecureCRT: el menú está en escritorio y llega el origen al backend", async ({ page }) => {
  const menu = page.getByRole("combobox", { name: "Importar de otra aplicación" });
  await expect(menu).toBeVisible();
  await menu.selectOption("putty");
  await expect(page.getByText("Importados 0 hosts de PuTTY")).toBeVisible();
  expect((await calls(page, "hosts_import"))[0].args).toMatchObject({ source: "putty" });
});

test("importar de Escritorio remoto (.rdp): llega el origen rdp al backend", async ({ page }) => {
  const menu = page.getByRole("combobox", { name: "Importar de otra aplicación" });
  await menu.selectOption("rdp");
  await expect(page.getByText("Importados 0 hosts de Escritorio remoto")).toBeVisible();
  expect((await calls(page, "hosts_import"))[0].args).toMatchObject({ source: "rdp" });
});

test("host RDP: sonido y carpeta apagados, y la escritura se quita al vaciar la carpeta", async ({ page }) => {
  await page.getByRole("button", { name: "Nuevo host" }).click();
  const dlg = page.getByRole("dialog");
  await dlg.getByLabel("Protocolo").selectOption("rdp");
  await expect(dlg.getByLabel("Reproducir aquí el sonido del equipo remoto")).not.toBeChecked();
  await expect(dlg.getByLabel("Carpeta compartida")).toHaveValue("");
  const write = dlg.getByLabel("Permitir al equipo remoto crear, cambiar y borrar en ella");
  await expect(write).toBeHidden();
  await dlg.getByRole("button", { name: "Elegir carpeta…" }).click();
  await expect(dlg.getByLabel("Carpeta compartida")).toHaveValue("/home/e2e/compartida");
  await write.check();
  await dlg.getByLabel("Carpeta compartida").fill("");
  await dlg.getByRole("button", { name: "Elegir carpeta…" }).click();
  await expect(write).not.toBeChecked();
  await dlg.getByLabel("Nombre").fill("win");
  await dlg.getByLabel("Host", { exact: true }).fill("win.example");
  await dlg.getByLabel("Usuario").fill("friki");
  await dlg.getByRole("button", { name: "Guardar" }).click();
  const [c] = await calls(page, "host_save");
  expect(c.args.host).toMatchObject({ rdp_drive: "/home/e2e/compartida", rdp_drive_write: false });
});

test("formulario de host: guardar envía un SessionConfig válido", async ({ page }) => {
  await page.getByRole("button", { name: "Nuevo host" }).click();
  const dlg = page.getByRole("dialog");
  await dlg.getByLabel("Nombre").fill("nuevo-srv");
  await dlg.getByLabel("Host", { exact: true }).fill("10.0.0.9");
  await dlg.getByRole("button", { name: "Guardar" }).click();
  await expect(dlg).toHaveCount(0);
  const [c] = await calls(page, "host_save");
  expect(c.args.previousName).toBeNull();
  expect(c.args.host).toMatchObject({
    name: "nuevo-srv", host: "10.0.0.9", port: 22, protocol: "ssh", folder: "", forwards: [], log: null,
    terminal: { emulation: expect.any(String), scrollback: expect.any(Number) },
    serial: { baud: expect.any(Number) },
  });
  expect(Array.isArray(c.args.host.auth) && Array.isArray(c.args.host.identity_files)).toBe(true);
  await expect(page.getByTitle("Conectar a nuevo-srv")).toBeVisible();
});

test("terminal: abre pestaña, pinta la salida y muestra el cifrado", async ({ page }, info) => {
  await page.getByTitle("Conectar a web-01").click();
  await expect(page.getByRole("tab", { name: "web-01" })).toBeVisible();
  await expect(page.locator(".xterm")).toBeVisible();
  await expect(page.locator(".xterm-rows")).toContainText("hola");
  await expect(page.getByText("Negociado: chacha20-poly1305@openssh.com")).toBeVisible();
  const [c] = await calls(page, "term_open");
  expect(c.args.target).toEqual({ kind: "saved", name: "web-01" });
  await shot(page, "terminal", info.project.name);
});

test("prompt: huella de host y respuesta acceptAndSave", async ({ page }) => {
  await page.evaluate(() =>
    (window as any).__mock.emitApp({
      type: "prompt", id: 42,
      prompt: { kind: "hostKeyUnknown", host: "web-01.example.com", port: 22, algorithm: "ssh-ed25519", fingerprint: "SHA256:abcDEF123" },
    }),
  );
  const dlg = page.getByRole("dialog", { name: "Host desconocido" });
  await expect(dlg).toBeVisible();
  await expect(dlg).toContainText("SHA256:abcDEF123");
  await dlg.getByRole("button", { name: "Aceptar y guardar" }).click();
  await expect(dlg).toHaveCount(0);
  const [c] = await calls(page, "prompt_answer");
  expect(c.args).toEqual({ id: 42, answer: { kind: "hostKey", decision: "acceptAndSave" } });
});

test("sftp: panel local relativo a la raíz y panel remoto", async ({ page }, info) => {
  await nav(page, "Ficheros").click();
  const local = page.getByRole("region", { name: "Local" });
  await expect(local.getByRole("row", { name: /notas\.txt/ })).toBeVisible();
  await expect(local.getByRole("button", { name: "Documents" })).toBeVisible(); // migas: raíz
  expect((await calls(page, "fs_list"))[0].args).toMatchObject({ fs: { kind: "local", root: "/home/e2e/Documents" }, path: "" });
  await local.getByRole("row", { name: /docs/ }).dblclick();
  await expect(local.getByRole("button", { name: "docs", exact: true })).toBeVisible();
  await expect(local.getByRole("row", { name: /informe\.pdf/ })).toBeVisible();
  expect((await calls(page, "fs_list")).at(-1)!.args.path).toBe("docs");

  await page.getByRole("combobox", { name: "Host remoto" }).selectOption("web-01");
  const remote = page.getByRole("region", { name: "Remoto · web-01" });
  await expect(remote.getByRole("row", { name: /leeme\.md/ })).toBeVisible();
  await remote.getByRole("row", { name: /var/ }).dblclick();
  await expect(remote.getByRole("button", { name: "log" })).toHaveCount(0);
  await expect(remote.getByRole("row", { name: /log/ })).toBeVisible();
  await shot(page, "sftp", info.project.name);
});

test("sftp: subir y descargar con botón, clic derecho y arrastrando", async ({ page }, info) => {
  await nav(page, "Ficheros").click();
  const local = page.getByRole("region", { name: "Local" });
  const subir = local.getByRole("button", { name: "Subir al host" });
  await local.getByRole("row", { name: /notas\.txt/ }).click();
  await expect(subir).toBeDisabled(); // sin conexión
  await page.getByRole("combobox", { name: "Host remoto" }).selectOption("web-01");
  const remote = page.getByRole("region", { name: "Remoto · web-01" });
  await expect(remote.getByRole("row", { name: /leeme\.md/ })).toBeVisible();

  // Selector de ficheros; al terminar, el panel remoto se actualiza solo.
  await remote.getByRole("button", { name: "Subir ficheros…" }).click();
  expect((await calls(page, "xfer_upload_paths"))[0].args).toMatchObject({ sftp: 7, paths: ["/home/e2e/Desktop/copia.tar"], remoteDir: "/" });
  await expect(remote.getByRole("row", { name: /copia\.tar/ })).toBeVisible();

  const last = async () => (await calls(page, "xfer_enqueue")).at(-1)!.args.jobs[0];
  await subir.click();
  expect(await last()).toMatchObject({ direction: "upload", src: "notas.txt", dst: "/notas.txt", recursive: false });

  await local.getByRole("row", { name: /docs/ }).click({ button: "right" });
  await shot(page, "sftp-menu", info.project.name);
  await page.getByRole("menuitem", { name: "Subir al host" }).click();
  expect(await last()).toMatchObject({ direction: "upload", src: "docs", dst: "/docs", recursive: true });

  await remote.getByRole("row", { name: /leeme\.md/ }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Descargar a la carpeta local" }).click();
  expect(await last()).toMatchObject({ direction: "download", src: "/leeme.md", dst: "leeme.md" });

  // Arrastre con el ratón, de un panel a otro; soltar en el mismo panel no hace nada.
  const drag = async (from: any, to: any) => {
    await from.hover();
    await page.mouse.down();
    await to.hover({ force: true });
    await page.mouse.up();
  };
  const n = (await calls(page, "xfer_enqueue")).length;
  await drag(local.getByRole("row", { name: /foto\.png/ }), local.getByRole("row", { name: /docs/ }));
  expect(await calls(page, "xfer_enqueue")).toHaveLength(n);
  await drag(local.getByRole("row", { name: /foto\.png/ }), remote.getByRole("row", { name: /etc/ }));
  expect(await calls(page, "xfer_enqueue")).toHaveLength(n + 1);
  expect(await last()).toMatchObject({ direction: "upload", src: "foto.png", dst: "/foto.png" });
});

test("sftp: abre y descarga enlaces a carpetas, y avisa de los rotos", async ({ page }, info) => {
  await nav(page, "Ficheros").click();
  await page.getByRole("combobox", { name: "Host remoto" }).selectOption("web-01");
  const remote = page.getByRole("region", { name: "Remoto · web-01" });
  await remote.getByRole("row", { name: /roto/ }).dblclick();
  await expect(page.getByRole("alert")).toContainText("«roto»");
  await shot(page, "sftp-links", info.project.name);
  await remote.getByRole("row", { name: /actual/ }).click();
  await remote.getByRole("button", { name: "Descargar a la carpeta local" }).click();
  expect((await calls(page, "xfer_enqueue"))[0].args.jobs[0]).toMatchObject({ src: "/actual", dst: "actual", recursive: true });
  await remote.getByRole("row", { name: /actual/ }).dblclick();
  await expect(remote.getByRole("row", { name: /release\.txt/ })).toBeVisible();
  await expect(page.getByRole("alert")).toHaveCount(0);
});

test("sftp: recargar muestra lo que ha cambiado sin salir de la carpeta", async ({ page }) => {
  await nav(page, "Ficheros").click();
  await page.getByRole("combobox", { name: "Host remoto" }).selectOption("web-01");
  const remote = page.getByRole("region", { name: "Remoto · web-01" });
  await remote.getByRole("row", { name: /var/ }).dblclick();
  await expect(remote.getByRole("row", { name: /log/ })).toBeVisible();
  const add = (name: string) => page.evaluate((n) => (window as any).__TAURI_INTERNALS__.invoke("e2e_remote_add", { path: "/var", name: n }), name);
  await add("uno.txt");
  await expect(remote.getByRole("row", { name: /uno/ })).toHaveCount(0);
  await remote.getByRole("button", { name: "Recargar" }).click();
  await expect(remote.getByRole("row", { name: /uno/ })).toBeVisible();
  await add("dos.txt");
  await remote.getByRole("row", { name: /log/ }).click({ button: "right" });
  await page.getByRole("menuitem", { name: "Recargar" }).click();
  await expect(remote.getByRole("row", { name: /dos/ })).toBeVisible();
  expect((await calls(page, "fs_list")).at(-1)!.args.path).toBe("/var");
});

test("hosts: las acciones del clic derecho actúan sobre ese host", async ({ page }) => {
  await page.getByTitle("Conectar a web-02").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Editar" }).click();
  await expect(page.getByRole("dialog").getByLabel("Nombre", { exact: true })).toHaveValue("web-02");
});

test("host: la contraseña va al llavero y no al fichero del host", async ({ page }, info) => {
  await page.getByRole("button", { name: "Nuevo host" }).click();
  const dlg = page.getByRole("dialog");
  await dlg.getByLabel("Nombre", { exact: true }).fill("con-clave");
  await dlg.getByLabel("Host", { exact: true }).fill("10.0.0.9");
  await dlg.getByRole("tab", { name: "Autenticación" }).click();
  await dlg.getByLabel("Contraseña", { exact: true }).fill("s3creta");
  await shot(page, "host-password", info.project.name);
  await dlg.getByRole("button", { name: "Guardar" }).click();
  await expect(page.getByTitle("Conectar a con-clave")).toBeVisible();
  expect((await calls(page, "host_password_set"))[0].args).toEqual({ name: "con-clave", password: "s3creta" });
  expect(JSON.stringify((await calls(page, "host_save")).map((c: any) => c.args))).not.toContain("s3creta");
});

test("llavero, snippets y redirecciones muestran los datos", async ({ page }, info) => {
  await nav(page, "Llavero").click();
  await expect(page.getByText("SHA256:keyFingerprintE2E")).toBeVisible();
  await expect(page.getByText("cifrada", { exact: true })).toBeVisible();
  await shot(page, "keychain", info.project.name);

  await nav(page, "Snippets").click();
  await expect(page.getByRole("button", { name: "uptime" })).toBeVisible();
  await expect(page.getByRole("button", { name: "disco" })).toBeVisible();
  await page.getByRole("button", { name: "disco" }).click();
  await expect(page.locator("textarea")).toHaveValue("df -h");
  await page.getByRole("button", { name: "Guardar" }).click();
  expect((await calls(page, "snippets_save"))[0].args.snippets).toEqual([
    { name: "uptime", command: "uptime" }, { name: "disco", command: "df -h" },
  ]);
  await shot(page, "snippets", info.project.name);

  // Las redirecciones necesitan una conexión abierta: se crea con una terminal.
  await nav(page, "Hosts").click();
  await page.getByTitle("Conectar a web-01").click();
  await expect(page.getByText("Negociado:")).toBeVisible();
  await nav(page, "Redirecciones").click();
  await expect(page.getByText("127.0.0.1:8080").first()).toBeVisible();
  await shot(page, "forwards", info.project.name);
});

test("ajustes: tema segmentado y atajos", async ({ page }, info) => {
  await nav(page, "Ajustes").click();
  await expect(page.getByRole("radiogroup", { name: "Tema" })).toBeVisible();
  await expect(page.getByRole("radio", { name: "Sistema" })).toHaveAttribute("aria-checked", "true");
  await shot(page, "settings", info.project.name);
});

test("hosts: vista en cuadrícula persistida, recientes y teclado", async ({ page }, info) => {
  // Recientes: los 3 con última conexión, el más reciente primero; router-casa (nunca usado) no entra.
  const recents = page.getByRole("list", { name: "Recientes" });
  await expect(page.getByRole("heading", { name: "Recientes" })).toBeVisible();
  await expect(recents.locator("[data-nav] .name")).toHaveText(["web-01", "db-01", "web-02"]);
  await expect(recents.locator("[data-nav]")).toHaveCount(3);

  await page.getByRole("button", { name: "Vista de cuadrícula" }).click();
  await expect(page.getByRole("button", { name: "Vista de cuadrícula" })).toHaveAttribute("aria-pressed", "true");
  await expect(page.locator("ul.grid").first()).toBeVisible();
  await expect(page.getByRole("img", { name: "Debian" }).first()).toBeVisible();
  await shot(page, "hosts-grid", info.project.name);

  // Persistencia tras recargar.
  await page.reload();
  await expect(page.getByRole("button", { name: "Vista de cuadrícula" })).toHaveAttribute("aria-pressed", "true");

  // Con filtro no hay sección Recientes.
  await page.getByRole("searchbox", { name: "Buscar hosts" }).fill("web");
  await expect(page.getByRole("heading", { name: "Recientes" })).toHaveCount(0);
  await page.getByRole("searchbox", { name: "Buscar hosts" }).fill("");

  // "/" enfoca el buscador; ↓ salta al primer host; → mueve; Enter conecta.
  await page.getByRole("heading", { name: "Hosts", level: 1 }).click(); // saca el foco del buscador
  await page.keyboard.press("/");
  await expect(page.getByRole("searchbox", { name: "Buscar hosts" })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(recents.locator("[data-nav]").first()).toBeFocused();
  await page.keyboard.press("ArrowRight");
  await expect(recents.locator("[data-nav]").nth(1)).toBeFocused();
  await page.keyboard.press("Control+e");
  await expect(page.getByRole("dialog")).toBeVisible();
  await page.keyboard.press("Escape");
  await page.getByRole("button", { name: "Vista de lista" }).click();
  await page.getByRole("list", { name: "Hosts" }).getByTitle("Conectar a router-casa").focus();
  await page.keyboard.press("Enter");
  await expect(page.getByRole("tab", { name: "router-casa" })).toBeVisible();
});

test("formulario: host serie con puerto de la lista y velocidad", async ({ page }) => {
  await page.getByRole("button", { name: "Nuevo host" }).click();
  const dlg = page.getByRole("dialog");
  await dlg.getByLabel("Nombre").fill("consola-serie");
  await dlg.getByLabel("Protocolo").selectOption("serial");
  await expect(dlg.getByLabel("Host", { exact: true })).toHaveCount(0);
  await dlg.getByRole("tab", { name: "Serie" }).click();
  await expect(dlg.getByRole("option", { name: /ttyUSB0 · USB/ })).toHaveCount(1);
  await dlg.getByLabel("Dispositivo").selectOption("/dev/ttyUSB0");
  await dlg.getByLabel("Velocidad (baud)").fill("250000");
  await dlg.getByRole("button", { name: "Guardar" }).click();
  await expect(dlg).toHaveCount(0);
  const [c] = await calls(page, "host_save");
  expect(c.args.host).toMatchObject({
    name: "consola-serie", protocol: "serial", port: 22,
    serial: { device: "/dev/ttyUSB0", baud: 250000, data_bits: 8, parity: "none", stop_bits: 1, flow: "none" },
  });
  await expect(page.getByTitle("Conectar a consola-serie")).toBeVisible();
});

test("formulario: host SSH con archivo de identidad elegido y validación del puerto", async ({ page }, info) => {
  await page.getByRole("button", { name: "Nuevo host" }).click();
  const dlg = page.getByRole("dialog");
  await dlg.getByLabel("Nombre").fill("ssh-clave");
  await dlg.getByLabel("Host", { exact: true }).fill("10.0.0.8");
  const guardar = dlg.getByRole("button", { name: "Guardar" });
  await expect(guardar).toBeEnabled();

  await dlg.getByLabel("Puerto", { exact: true }).fill("70000");
  await expect(dlg.getByText("Puerto entre 1 y 65535")).toBeVisible();
  await expect(guardar).toBeDisabled();
  await dlg.getByLabel("Puerto", { exact: true }).fill("2222");
  await expect(guardar).toBeEnabled();

  await dlg.getByRole("tab", { name: "Autenticación" }).click();
  await dlg.getByRole("button", { name: "Elegir archivo…" }).click();
  await expect(dlg.getByLabel("Archivo de identidad 1")).toHaveValue("/home/e2e/.ssh/id_ed25519");
  await shot(page, "host-ssh", info.project.name);
  await guardar.click();
  await expect(dlg).toHaveCount(0);
  const [c] = await calls(page, "host_save");
  expect(c.args.host).toMatchObject({ name: "ssh-clave", host: "10.0.0.8", port: 2222, protocol: "ssh", identity_files: ["/home/e2e/.ssh/id_ed25519"] });
});

test("menú contextual: iconos, teclado y peligro; tema rápido sincronizado", async ({ page }) => {
  await page.getByTitle("Conectar a web-01").click({ button: "right" });
  const menu = page.getByRole("menu");
  await expect(menu.getByRole("menuitem")).toHaveCount(12);
  await expect(menu.locator(".ico svg")).toHaveCount(12);
  await expect(menu.getByRole("menuitem", { name: "Conectar" })).toBeFocused();
  await page.keyboard.press("ArrowDown");
  await expect(menu.getByRole("menuitem", { name: "Abrir SFTP" })).toBeFocused();
  await page.keyboard.press("End");
  await expect(menu.getByRole("menuitem", { name: "Eliminar" })).toBeFocused();
  await expect(menu.getByRole("menuitem", { name: "Eliminar" })).toHaveClass(/danger/);
  await page.keyboard.press("ArrowDown");
  await expect(menu.getByRole("menuitem", { name: "Conectar" })).toBeFocused();
  await page.keyboard.press("Escape");
  await expect(menu).toHaveCount(0);

  await page.getByRole("button", { name: /Tema: Sistema/ }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "light");
  await page.getByRole("button", { name: /Tema: Claro/ }).click();
  await expect(page.locator("html")).toHaveAttribute("data-theme", "dark");
  expect((await calls(page, "settings_save")).at(-1)!.args.settings.theme).toBe("dark");
  await nav(page, "Ajustes").click();
  await expect(page.getByRole("radio", { name: "Oscuro" })).toHaveAttribute("aria-checked", "true");
});

test("hosts: comprobar, encender, copiar e instalar la clave desde el menú", async ({ page }, info) => {
  await page.evaluate(() => Object.defineProperty(navigator, "clipboard", { value: { writeText: async (s: string) => { (window as any).__clip = s; } } }));
  const pick = async (host: string, item: string) => {
    await page.getByTitle(`Conectar a ${host}`).click({ button: "right" });
    await page.getByRole("menuitem", { name: item }).click();
  };
  await pick("web-01", "Comprobar si responde");
  await expect(page.getByText("web-01 responde: 192.0.2.10, puerto 22, 12 ms")).toBeVisible();
  await pick("db-01", "Comprobar si responde");
  await expect(page.getByText("db-01 no responde: sin respuesta en 5 s")).toBeVisible();
  await pick("web-01", "Encender por red");
  expect((await calls(page, "host_wake"))[0].args).toEqual({ name: "web-01" });
  await pick("db-01", "Copiar comando SSH");
  expect(await page.evaluate(() => (window as any).__clip)).toBe("ssh -p 2222 admin@db-01.example.com");

  // Sin MAC no se ofrece encenderlo.
  await page.getByTitle("Conectar a db-01").click({ button: "right" });
  await expect(page.getByRole("menuitem", { name: "Encender por red" })).toHaveCount(0);
  await shot(page, "host-menu", info.project.name);
  await page.keyboard.press("Escape");

  await pick("db-01", "Instalar mi clave…");
  const dlg = page.getByRole("dialog", { name: "Instalar una clave en «db-01»" });
  await shot(page, "host-key", info.project.name);
  await dlg.getByRole("button", { name: "Instalar" }).click();
  await expect(dlg).toHaveCount(0);
  expect((await calls(page, "conn_open"))[0].args).toEqual({ host: "db-01", tool: true });
  expect((await calls(page, "key_install"))[0].args).toEqual({ conn: 1, keyPath: "/home/e2e/.ssh/id_ed25519.pub" });
  expect(await calls(page, "conn_close")).toHaveLength(1);
});

test("hosts: la MAC se valida en el formulario", async ({ page }) => {
  await page.getByTitle("Conectar a db-01").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Editar" }).click();
  const mac = page.getByLabel(/Dirección MAC/);
  await mac.fill("00:11");
  await expect(mac).toHaveAttribute("aria-invalid", "true");
  await mac.fill("00-11-22-33-44-55");
  await expect(mac).not.toHaveAttribute("aria-invalid", "true");
});

test("hosts: buscar en la red y rellenar el formulario", async ({ page }, info) => {
  await page.getByRole("button", { name: "Nuevo host" }).first().click();
  await page.getByRole("button", { name: "Buscar en la red" }).click();
  const dlg = page.getByRole("dialog", { name: "Buscar en la red" });
  const red = dlg.getByLabel("Red", { exact: true });
  await expect(red).toHaveValue("192.168.1.0/24");
  // Abrirlo no busca nada.
  expect(await calls(page, "lan_scan")).toHaveLength(0);

  await red.fill("8.8.8.0/24");
  await dlg.getByRole("button", { name: "Buscar" }).click();
  await expect(dlg.getByRole("alert")).toHaveText("solo se puede buscar en redes privadas");

  await red.fill("192.168.1.0/24");
  await dlg.getByLabel("Puertos SSH").fill("22, x");
  await expect(dlg.getByRole("button", { name: "Buscar" })).toBeDisabled();
  await dlg.getByLabel("Puertos SSH").fill("22, 2222");
  await dlg.getByRole("button", { name: "Buscar" }).click();
  expect((await calls(page, "lan_scan"))[1].args).toMatchObject({ network: "192.168.1.0/24", sshPorts: [22, 2222], rdpPorts: [3389], ftpPorts: [21] });
  await expect(dlg.getByRole("listitem")).toHaveCount(2);
  await expect(dlg.getByRole("listitem").first()).toContainText("192.168.1.9:2222");
  await shot(page, "host-lan", info.project.name);
  await dlg.getByRole("button", { name: "Parar" }).click();
  await expect(dlg.getByText("Búsqueda parada. Encontrados: 2")).toBeVisible();
  expect(await calls(page, "lan_stop")).toHaveLength(1);

  await dlg.getByRole("button", { name: /nas\.lan/ }).click();
  await expect(dlg).toHaveCount(0);
  await expect(page.getByLabel("Nombre", { exact: true })).toHaveValue("nas");
  await expect(page.getByLabel(/Dirección MAC/)).toHaveValue("00:11:22:33:44:55");
  await expect(page.getByLabel("Puerto", { exact: true })).toHaveValue("2222");

  // Escape cierra solo la búsqueda, y los puertos se recuerdan.
  await page.getByRole("button", { name: "Buscar en la red" }).click();
  await expect(dlg.getByLabel("Puertos SSH")).toHaveValue("22, 2222");
  await page.keyboard.press("Escape");
  await expect(dlg).toHaveCount(0);
  await expect(page.getByLabel("Nombre", { exact: true })).toHaveValue("nas");
});

const typed = async (page: import("@playwright/test").Page) =>
  (await calls(page, "term_write")).map((c) => String.fromCharCode(...c.args.data));

test("ficha: estado del host y acciones en una pestaña nueva", async ({ page }, info) => {
  await page.getByTitle("Conectar a web-01").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Ficha del host" }).click();
  await expect(page.getByText("Rocky Linux 10.3 (Red Quartz) · encendido hace 41 días")).toBeVisible();
  expect((await calls(page, "conn_open"))[0].args).toEqual({ host: "web-01", tool: true });
  await expect(page.getByText("Fallidos: 2")).toBeVisible();
  await expect(page.getByText("22, 80, 443")).toBeVisible();
  await expect(page.getByText("sshd.service")).toHaveCount(0);
  await page.getByLabel("Buscar servicio").fill("openssh");
  await expect(page.getByText("sshd.service")).toBeVisible();
  await page.getByLabel("Buscar servicio").fill("");
  // Un nombre hostil se enseña sin botones.
  await expect(page.getByRole("listitem").filter({ hasText: "malo" }).getByRole("button")).toHaveCount(0);
  await shot(page, "host-info", info.project.name);
  await page.getByRole("button", { name: "Apagar equipo" }).scrollIntoViewIfNeeded();
  await shot(page, "host-info-system", info.project.name);

  // Lo que cambia algo pide confirmación; cancelar no abre nada.
  const nginx = page.getByRole("listitem").filter({ hasText: "nginx.service" });
  await nginx.getByRole("button", { name: "Reiniciar" }).click();
  const ask = page.getByRole("alertdialog");
  await expect(ask).toContainText("web-01");
  await expect(ask).toContainText("sudo systemctl restart 'nginx.service'");
  await shot(page, "host-info-confirm", info.project.name);
  await ask.getByRole("button", { name: "Cancelar" }).click();
  expect(await calls(page, "term_open")).toHaveLength(0);

  await nginx.getByRole("button", { name: "Reiniciar" }).click();
  await ask.getByRole("button", { name: "Reiniciar nginx.service" }).click();
  await expect.poll(() => typed(page)).toEqual(["sudo systemctl restart 'nginx.service'; systemctl --no-pager status 'nginx.service'\r"]);
  expect((await calls(page, "term_open"))[0].args.target).toEqual({ kind: "saved", name: "web-01" });
  // Al salir de la ficha se cierra su conexión, y al volver sigue ahí.
  expect(await calls(page, "conn_close")).toHaveLength(1);
  await nav(page, "Hosts").click();
  await expect(page.getByRole("heading", { name: "web-01" })).toBeVisible();
  // Volver a la terminal no repite el comando.
  await nav(page, "Terminal").click();
  await page.waitForTimeout(600);
  expect(await typed(page)).toHaveLength(1);
  await nav(page, "Hosts").click();
  await page.getByRole("button", { name: "Volver a los hosts" }).click();
  await expect(page.getByRole("heading", { name: "Hosts", exact: true })).toBeVisible();
});

test("snippets: añade comandos típicos sin pisar los que hay", async ({ page }, info) => {
  await nav(page, "Snippets").click();
  await page.getByRole("button", { name: "Comandos típicos" }).click();
  const dlg = page.getByRole("dialog", { name: "Añadir comandos típicos" });
  await expect(dlg.getByRole("checkbox")).toHaveCount(11);
  await dlg.getByLabel(/^Memoria/).check();
  await dlg.getByLabel(/^Puertos a la escucha/).check();
  await shot(page, "snippet-presets", info.project.name);
  await dlg.getByRole("button", { name: "Añadir (2)" }).click();
  await expect(dlg).toHaveCount(0);
  expect((await calls(page, "snippets_save"))[0].args.snippets.map((s: any) => s.name)).toEqual(["uptime", "disco", "Memoria", "Puertos a la escucha"]);
  await page.getByRole("button", { name: "Comandos típicos" }).click();
  await expect(dlg.getByRole("checkbox")).toHaveCount(9);
});

test("ftp: se da de alta cifrado por defecto y conectar abre sus ficheros", async ({ page }, info) => {
  await page.getByRole("button", { name: "Nuevo host" }).click();
  const dlg = page.getByRole("dialog", { name: "Nuevo host" });
  await dlg.getByLabel("Nombre").fill("nas");
  await dlg.getByLabel("Protocolo").selectOption("ftp");
  await dlg.getByLabel("Host", { exact: true }).fill("192.168.1.9");
  const port = dlg.getByRole("spinbutton", { name: "Puerto" });
  await expect(port).toHaveValue("21");
  await expect(dlg.getByRole("tab", { name: "Terminal" })).toHaveCount(0);
  // Sin usuario es anónimo y no hay contraseña que pedir.
  await expect(dlg.getByLabel("Contraseña")).toHaveCount(0);
  await dlg.getByLabel("Usuario").fill("antonio");
  await dlg.getByLabel("Contraseña").fill("s3creta");
  const security = dlg.getByLabel("Cifrado");
  await expect(security).toHaveValue("tls");
  await security.selectOption("implicit");
  await expect(port).toHaveValue("990");
  await security.selectOption("plain");
  await expect(port).toHaveValue("21");
  await expect(dlg.getByText(/viajan en claro/)).toBeVisible();
  await dlg.getByLabel("Nombres de fichero").selectOption("iso-8859-1");
  await shot(page, "host-ftp", info.project.name);
  await dlg.getByRole("button", { name: "Guardar" }).click();
  await expect(dlg).toHaveCount(0);
  expect((await calls(page, "host_save"))[0].args.host).toMatchObject({ protocol: "ftp", port: 21, user: "antonio", ftp_security: "plain", encoding: "iso-8859-1" });
  expect((await calls(page, "host_password_set"))[0].args).toEqual({ name: "nas", password: "s3creta" });

  await page.getByTitle("Conectar a nas").click();
  await expect(page.getByRole("region", { name: "Remoto · nas" }).getByRole("row", { name: /leeme\.md/ })).toBeVisible();
  expect((await calls(page, "conn_open"))[0].args).toMatchObject({ host: "nas" });
  expect(await calls(page, "term_open")).toEqual([]);
  // Las redirecciones son de SSH: la conexión FTP no se ofrece.
  await nav(page, "Redirecciones").click();
  await expect(page.getByRole("option", { name: "nas" })).toHaveCount(0);
});

test("sftp: se abre en la carpeta personal", async ({ page }) => {
  await page.evaluate(() => { (window as any).__sftpHome = "/var"; });
  await page.getByTitle("Conectar a web-01").click({ button: "right" });
  await page.getByRole("menuitem", { name: "Abrir SFTP" }).click();
  await expect(page.getByText("log", { exact: true })).toBeVisible();
  expect((await calls(page, "fs_list")).at(-1)!.args).toMatchObject({ fs: { kind: "remote" }, path: "/var" });
});

test("ajustes: parámetros generales de SSH y SFTP", async ({ page }) => {
  await nav(page, "Ajustes").click();
  await page.getByLabel(/Tiempo máximo para conectar/).fill("40");
  await page.getByLabel(/Ficheros a la vez dentro de una carpeta/).fill("99");
  await page.getByLabel(/Límite de velocidad/).fill("500");
  await page.getByLabel(/Límite de velocidad/).press("Tab");
  await expect(page.getByLabel(/Ficheros a la vez dentro de una carpeta/)).toHaveValue("16");
  expect((await calls(page, "settings_save")).at(-1)!.args.settings).toMatchObject({ sshTimeout: 40, sshKeepalive: 30, sftpFiles: 16, sftpLimit: 500 });
  await page.getByLabel(/Ficheros a la vez dentro de una carpeta/).fill("50");
  await page.getByLabel(/Ficheros a la vez dentro de una carpeta/).press("Tab");
  await expect(page.getByLabel(/Ficheros a la vez dentro de una carpeta/)).toHaveValue("16");
});

for (const [w, h] of [[1024, 700], [860, 640]] as const) {
  test(`responsive ${w}x${h}: rail de iconos y sin scroll horizontal`, async ({ page }, info) => {
    await page.setViewportSize({ width: w, height: h });
    const rail = page.getByRole("navigation", { name: "Principal" });
    await expect(rail).toBeVisible();
    if (w < 1100) {
      // Solo iconos: el texto se oculta, el nombre sigue accesible.
      await expect(page.locator(".item .label").first()).toBeHidden();
      expect((await rail.boundingBox())!.width).toBeLessThanOrEqual(60);
    }
    await expect(nav(page, "Llavero")).toBeVisible();
    for (const view of ["Hosts", "Ficheros", "Llavero", "Snippets", "Redirecciones", "Ajustes"]) {
      await nav(page, view).click();
      const overflow = await page.evaluate(() => {
        const m = document.querySelector("main")!;
        return { main: m.scrollWidth - m.clientWidth, doc: document.documentElement.scrollWidth - innerWidth };
      });
      expect(overflow, view).toEqual({ main: 0, doc: 0 });
    }
    await shot(page, `responsive-${w}`, info.project.name);
  });
}

test("otp: añade por URI, muestra el código y lo asigna a un host SSH", async ({ page }) => {
  await nav(page, "Llavero").click();
  const uri = "otpauth://totp/Acme:ana?secret=JBSWY3DPEHPK3PXP&issuer=Acme";
  await page.getByLabel(/URI otpauth/).fill(uri);
  await page.getByRole("button", { name: "Añadir", exact: true }).click();
  await expect(page.getByText("Entrada «ana» añadida")).toBeVisible();
  await expect(page.getByText("123 456")).toBeVisible();
  // El secreto no se queda en el formulario tras enviarlo.
  await expect(page.getByLabel(/URI otpauth/)).toHaveValue("");
  expect((await calls(page, "otp_add"))[0].args.req).toEqual({ kind: "uri", uri });

  // La entrada aparece en el host y el enlace viaja en host_save.
  await nav(page, "Hosts").click();
  await page.getByRole("button", { name: "Nuevo host" }).click();
  const dlg = page.getByRole("dialog");
  await dlg.getByLabel("Nombre").fill("otp-srv");
  await dlg.getByLabel("Host", { exact: true }).fill("10.0.0.7");
  await dlg.getByRole("tab", { name: "Autenticación" }).click();
  await dlg.getByLabel(/OTP \(MFA\)/).selectOption("ana");
  await dlg.getByLabel("Texto del prompt").fill("Verification");
  await dlg.getByRole("button", { name: "Guardar" }).click();
  await expect(dlg).toHaveCount(0);
  const [c] = await calls(page, "host_save");
  expect(c.args.host.otp).toEqual({ entry: "ana", prompt: "Verification" });
});
