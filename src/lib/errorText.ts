/** Ошибка строкой для журнала: команда Tauri отказывает строкой, а не Error. */
export function errorText(err: unknown): string {
  if (err instanceof Error) return err.message;
  return typeof err === "string" ? err : (JSON.stringify(err) ?? String(err));
}
