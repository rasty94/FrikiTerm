import { expect, test, vi } from "vitest";
import { ACK_BYTES, acker } from "./flow";

test("confirma en bloques y no pierde la cuenta", () => {
  const send = vi.fn();
  const ack = acker(send);
  ack(ACK_BYTES - 1);
  expect(send).not.toHaveBeenCalled();
  ack(11);
  expect(send).toHaveBeenLastCalledWith(ACK_BYTES + 10);
  ack(1);
  expect(send).toHaveBeenCalledTimes(1);
});
