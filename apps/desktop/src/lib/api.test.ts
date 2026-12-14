import { describe, expect, it, vi } from "vitest";

const seen: number[][] = [];
vi.mock("@tauri-apps/api/core", () => ({
  Channel: class {},
  // La primera escritura tarda más que las siguientes: sin cola llegarían al revés.
  invoke: vi.fn(async (_cmd: string, args: { data: number[] }) => {
    await new Promise((r) => setTimeout(r, args.data[0] === 1 ? 30 : 1));
    if (args.data[0] === 3) throw new Error("fallo");
    seen.push(args.data);
  }),
}));

const { termWrite } = await import("./api");

describe("termWrite", () => {
  it("entrega en orden aunque una escritura tarde o falle", async () => {
    const ps = [1, 2, 3, 4].map((b) => termWrite(7, new Uint8Array([b])));
    await Promise.allSettled(ps);
    expect(seen).toEqual([[1], [2], [4]]);
    await expect(ps[2]).rejects.toThrow("fallo");
  });
});
