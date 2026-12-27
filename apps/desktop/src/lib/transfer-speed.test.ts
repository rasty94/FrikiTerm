import { afterEach, beforeEach, expect, test, vi } from "vitest";
import { handleAppEvent, sessions } from "./sessions.svelte";
import type { TransferEvent } from "./types";

const MB = 1024 * 1024;
const send = (ev: TransferEvent) => handleAppEvent({ type: "transfer", sftp: 1, ev });
const job = () => sessions.jobs[0];

beforeEach(() => {
  vi.useFakeTimers();
  sessions.jobs = [];
});
afterEach(() => vi.useRealTimers());

test("velocidad reciente mientras copia y media al terminar", () => {
  send({ type: "started", id: 1, file: "a", total: 10 * MB, offset: 0 });
  vi.advanceTimersByTime(100);
  send({ type: "progress", id: 1, file: "a", done: MB });
  expect(job().speed).toBeNull(); // aún no hay medio segundo de medida
  vi.advanceTimersByTime(900);
  send({ type: "progress", id: 1, file: "a", done: 4 * MB });
  expect(job().speed).toBe(4 * MB);
  vi.advanceTimersByTime(1000);
  send({ type: "finished", id: 1, bytes: 10 * MB });
  expect(job().speed).toBe(5 * MB);
});

test("lo reanudado no cuenta, y una carpeta suma sus ficheros", () => {
  send({ type: "started", id: 1, file: "a", total: 100 * MB, offset: 90 * MB });
  vi.advanceTimersByTime(250);
  send({ type: "progress", id: 1, file: "a", done: 91 * MB });
  send({ type: "started", id: 1, file: "b", total: MB, offset: 0 });
  vi.advanceTimersByTime(250);
  send({ type: "progress", id: 1, file: "b", done: MB });
  expect(job().speed).toBe(4 * MB);
});

test("ficheros a la vez: la fila no salta de uno a otro y la velocidad los suma", () => {
  send({ type: "started", id: 1, file: "a", total: 4 * MB, offset: 0 });
  send({ type: "started", id: 1, file: "b", total: 2 * MB, offset: 0 });
  vi.advanceTimersByTime(200);
  send({ type: "progress", id: 1, file: "a", done: MB });
  send({ type: "progress", id: 1, file: "b", done: MB });
  expect(job()).toMatchObject({ file: "a", done: MB, total: 4 * MB });
  vi.advanceTimersByTime(300);
  send({ type: "progress", id: 1, file: "a", done: 4 * MB });
  expect(job().speed).toBe(10 * MB); // 5 MB en medio segundo
  send({ type: "progress", id: 1, file: "a", done: 4 * MB }); // aviso final repetido
  send({ type: "progress", id: 1, file: "b", done: 1.5 * MB });
  expect(job()).toMatchObject({ file: "b", done: 1.5 * MB, total: 2 * MB });
  vi.advanceTimersByTime(500);
  send({ type: "progress", id: 1, file: "b", done: 2 * MB });
  expect(job().speed).toBe((10 * MB + 2 * MB) / 2);
});
