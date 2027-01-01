// Un diálogo que aparece mientras se escribe en un terminal no debe recibir esas teclas: una contraseña
// podría acabar en el campo de otro servidor, o un Intro aceptar algo.
if (typeof document !== "undefined")
  document.addEventListener(
    "keydown",
    (e) => {
      const el = e.target;
      if (el instanceof HTMLElement && el.classList.contains("xterm-helper-textarea")) el.dataset.typed = "1";
    },
    true,
  );

/** ¿El foco está en un terminal en el que ya se ha tecleado? */
export function typingInTerminal(): boolean {
  const el = document.activeElement;
  return el instanceof HTMLElement && el.classList.contains("xterm-helper-textarea") && el.dataset.typed === "1";
}
