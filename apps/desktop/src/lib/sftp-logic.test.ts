import { describe, expect, it, test } from "vitest";
import type { EntryDto } from "./types";
import { dropPoint, isDir, breadcrumb, formatMtime, formatSize, joinPath, parentPath, pickLocalHint, relBreadcrumb, relParent, rootLabel, sortEntries, clashes } from "./sftp-logic";

const e = (name: string, kind: EntryDto["kind"], size = 0, mtime: number | null = null): EntryDto => ({
  name,
  path: `/x/${name}`,
  kind,
  target: null,
  size,
  mtime,
  mode: null,
});

describe("sortEntries", () => {
  const list = [e("b.txt", "file", 10, 5), e("a", "dir", 0, 1), e("c.txt", "file", 1, 9), e("file10", "file", 2, 2), e("file2", "file", 3, 3)];

  test("carpetas primero, nombre natural asc", () => {
    const names = sortEntries(list, { key: "name", dir: "asc" }).map((x) => x.name);
    expect(names).toEqual(["a", "b.txt", "c.txt", "file2", "file10"]);
  });

  test("por tamaño desc dentro de cada grupo", () => {
    const names = sortEntries(list, { key: "size", dir: "desc" }).map((x) => x.name);
    expect(names).toEqual(["a", "b.txt", "file2", "file10", "c.txt"]);
  });

  test("no muta la entrada", () => {
    const copy = [...list];
    sortEntries(list, { key: "mtime", dir: "asc" });
    expect(list).toEqual(copy);
  });
});

describe("rutas", () => {
  test("joinPath evita barras dobles", () => {
    expect(joinPath("/", "etc")).toBe("/etc");
    expect(joinPath("/home/u", "f")).toBe("/home/u/f");
    expect(joinPath("/home/u/", "f")).toBe("/home/u/f");
  });

  test("parentPath sube hasta la raíz", () => {
    expect(parentPath("/home/u/docs")).toBe("/home/u");
    expect(parentPath("/home")).toBe("/");
    expect(parentPath("/")).toBe("/");
  });

  test("breadcrumb", () => {
    expect(breadcrumb("/home/u")).toEqual([
      { label: "/", path: "/" },
      { label: "home", path: "/home" },
      { label: "u", path: "/home/u" },
    ]);
    expect(breadcrumb("/")).toEqual([{ label: "/", path: "/" }]);
  });
});

describe("rutas locales relativas a la raíz", () => {
  test("joinPath desde la raíz relativa (\"\") no añade barra inicial", () => {
    expect(joinPath("", "docs")).toBe("docs");
    expect(joinPath("docs", "a.txt")).toBe("docs/a.txt");
  });

  test("relParent: la raíz es su propio padre; sube un nivel en anidadas", () => {
    expect(relParent("")).toBe("");
    expect(relParent("docs")).toBe("");
    expect(relParent("docs/2024/x")).toBe("docs/2024");
  });

  test("rootLabel toma el último segmento de la raíz absoluta", () => {
    expect(rootLabel("/Users/x")).toBe("x");
    expect(rootLabel("/Users/x/")).toBe("x");
    expect(rootLabel("/")).toBe("/");
  });

  test("relBreadcrumb: raíz con su nombre, luego segmentos relativos", () => {
    expect(relBreadcrumb("x", "")).toEqual([{ label: "x", path: "" }]);
    expect(relBreadcrumb("x", "docs/2024")).toEqual([
      { label: "x", path: "" },
      { label: "docs", path: "docs" },
      { label: "2024", path: "docs/2024" },
    ]);
  });
});

describe("formatSize", () => {
  test("unidades base 1024", () => {
    expect(formatSize(0)).toBe("0 B");
    expect(formatSize(1536)).toBe("1.5 KB");
    expect(formatSize(1024 * 1024 * 3)).toBe("3.0 MB");
    expect(formatSize(-1)).toBe("—");
  });
});

test("formatMtime: compacto, sin segundos y en el locale dado", () => {
  expect(formatMtime(null)).toBe("—");
  const want = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" }).format(new Date(1700000000 * 1000));
  expect(formatMtime(1700000000)).toBe(want);
  expect(want).not.toMatch(/:\d\d:\d\d/);
});

describe("pickLocalHint", () => {
  test("en escritorio no hay aviso (el botón elige carpeta)", () => {
    expect(pickLocalHint(false, "/home/u")).toBeNull();
  });
  test("en Android explica dónde se guardan los ficheros", () => {
    expect(pickLocalHint(true, "/data/FrikiTerm")).toBe("En Android los ficheros se guardan en /data/FrikiTerm");
  });
});

test("dropPoint: solo Windows da píxeles físicos", () => {
  expect(dropPoint({ x: 900, y: 300 }, 2, false)).toEqual({ x: 900, y: 300 });
  expect(dropPoint({ x: 900, y: 300 }, 1.5, true)).toEqual({ x: 600, y: 200 });
});

test("un enlace a carpeta se ordena y se abre como carpeta", () => {
  const link = { ...e("z", "symlink"), target: "dir" as const };
  expect(isDir(link)).toBe(true);
  expect(isDir(e("roto", "symlink"))).toBe(false);
  expect(sortEntries([e("a.txt", "file"), link], { key: "name", dir: "asc" }).map((x) => x.name)).toEqual(["z", "a.txt"]);
});

describe("clashes", () => {
  it("solo devuelve los nombres que pisarían algo", () => {
    expect(clashes(["a.txt", "b"], ["a.txt", "c"], false)).toEqual(["a.txt"]);
    expect(clashes(["A.txt"], ["a.txt"], false)).toEqual([]);
    expect(clashes(["A.txt", "cafe\u0301"], ["a.txt", "caf\u00e9"], true)).toEqual(["a.txt", "caf\u00e9"]);
  });
});
