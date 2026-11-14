// Normalising and reporting failures of backend calls.
import { toast } from "$lib/ui/toast/toast.svelte";
import { errorLabel } from "./labels";
import type { ServiceError } from "./types";

const UNKNOWN_ERROR_CODE = "audio.unknown";
/** Code of the error raised when no backend is reachable (plain browser, production build). */
export const BACKEND_UNAVAILABLE_CODE = "audio.backend_unavailable";

export type Result<T> = { ok: true; value: T } | { ok: false; error: ServiceError };

/** Normalises anything thrown by `invoke` into a `ServiceError`. */
export function toServiceError(error: unknown): ServiceError {
  if (typeof error === "object" && error !== null && "code" in error) {
    const { code, message } = error as Partial<ServiceError>;
    return { code: String(code), message: String(message ?? "") };
  }
  return { code: UNKNOWN_ERROR_CODE, message: String(error) };
}

/** Runs a backend call and returns its outcome instead of throwing. */
export async function attempt<T>(action: () => Promise<T>): Promise<Result<T>> {
  try {
    return { ok: true, value: await action() };
  } catch (error) {
    return { ok: false, error: toServiceError(error) };
  }
}

/** Shows a failure as a toast with its localised label. */
export function reportError(error: ServiceError): void {
  toast.danger(errorLabel(error));
}

/** Runs a backend call; a failure becomes a toast and the result is `undefined`. */
export async function guarded<T>(action: () => Promise<T>): Promise<T | undefined> {
  const result = await attempt(action);
  if (result.ok) return result.value;
  reportError(result.error);
  return undefined;
}
