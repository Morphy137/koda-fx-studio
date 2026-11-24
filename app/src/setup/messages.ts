// Translated text for backend errors (`setup.error.<code>`, details as parameters).
import { t } from "$lib/i18n/index.svelte";
import type { SetupError } from "./api";

export function errorMessage(error: SetupError): string {
  const key = `setup.error.${error.code}`;
  const text = t(key, error);
  return text === key ? t("setup.error.unknown") : text;
}
