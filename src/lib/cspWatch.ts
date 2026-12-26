// Нарушения CSP в настоящем окне. Политика из tauri.conf.json действует только в
// `tauri build`: `tauri dev` грузит окно с Vite без неё. Нарушение молчит — заблокированный
// <style> просто не даёт листа, заблокированный fetch к ipc:// Tauri меняет на postMessage —
// поэтому отладочный прогон (lib/e2e.ts) пишет их в лог. Копим с первой строки main.tsx,
// раньше <style> темы; в релизе вызова нет (под __FAIRSAVE_E2E__), модуль выпадает.

export interface CspViolation {
  /** Нарушенная директива: style-src-elem, connect-src, … */
  directive: string;
  /** Что заблокировано: адрес или «inline» */
  blocked: string;
  /** Начало заблокированного кода — у встроенных стилей и скриптов */
  sample: string;
}

const seen: CspViolation[] = [];
const listeners = new Set<(v: CspViolation) => void>();
let watching = false;

/** Начать копить нарушения CSP. Повторный вызов ничего не делает. */
export function watchCsp(): void {
  if (watching || typeof document === "undefined") return;
  watching = true;
  document.addEventListener("securitypolicyviolation", (e) => {
    const v: CspViolation = {
      directive: e.effectiveDirective || e.violatedDirective,
      blocked: e.blockedURI,
      sample: e.sample,
    };
    seen.push(v);
    for (const cb of listeners) cb(v);
  });
}

/** Всё, что накопилось с начала. */
export function cspViolations(): readonly CspViolation[] {
  return seen;
}

/** Слушать новые нарушения; возвращает отписку. */
export function onCspViolation(cb: (v: CspViolation) => void): () => void {
  listeners.add(cb);
  return () => {
    listeners.delete(cb);
  };
}

/**
 * Встали ли стили на самом деле. <style> без листа — заблокирован политикой;
 * --fs-gutter задаёт cssVariablesResolver темы через <style> Mantine — если его
 * нет, окно без переменных темы, даже когда нарушение почему-то не пришло.
 */
export function styleHealth(): { styles: number; blocked: number; themeVars: boolean } {
  const els = Array.from(document.querySelectorAll("style"));
  return {
    styles: els.length,
    blocked: els.filter((s) => !s.sheet).length,
    themeVars: getComputedStyle(document.documentElement).getPropertyValue("--fs-gutter").trim() !== "",
  };
}
