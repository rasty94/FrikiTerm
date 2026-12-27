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
