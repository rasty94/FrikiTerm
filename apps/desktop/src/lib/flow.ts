/** Bytes pintados que se acumulan antes de confirmar; muy por debajo del freno del backend (1 MiB). */
export const ACK_BYTES = 128 * 1024;

/** Cuenta lo que xterm ya ha procesado y lo confirma al backend en bloques. */
export function acker(send: (bytes: number) => void): (bytes: number) => void {
  let pending = 0;
  return (bytes) => {
    pending += bytes;
    if (pending < ACK_BYTES) return;
    send(pending);
    pending = 0;
  };
}
