// Las pruebas comparan textos en español; Node reporta `navigator.language` en inglés.
import { setLangPref } from "./i18n.svelte";

setLangPref("es");
