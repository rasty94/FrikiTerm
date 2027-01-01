/** Sin ESC ni CSI (C1): un `ESC[201~` oculto cerraría el pegado entre corchetes y lo que sigue se ejecutaría. */
export const cleanPaste = (text: string): string => text.replace(/[\x1b\x9b]/g, "");

/** Controles que el terminal interpretaría (todos menos tabulador y saltos de línea). */
export const hasControlChars = (text: string): boolean => /[\x00-\x08\x0b\x0c\x0e-\x1f\x7f-\x9f]/.test(text);

/**
 * Se pide confirmación si hay caracteres de control o si el pegado ejecutaría algo sin verlo:
 * cualquier salto sin *bracketed paste*; con él, varias líneas (salvo un salto final).
 */
export function needsPasteConfirm(text: string, bracketed: boolean): boolean {
  if (hasControlChars(text)) return true;
  return /[\r\n]/.test(bracketed ? text.replace(/\r?\n$|\r$/, "") : text);
}
