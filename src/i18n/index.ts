import { createContext, createElement, useContext, useMemo, type ReactNode } from "react";
import { en, enPlural, type MessageKey, type PluralForms, type PluralKey } from "./en";
import { ru, ruPlural } from "./ru";

export type Lang = "en" | "ru";
export type { MessageKey, PluralKey };

const dictionaries: Record<Lang, Record<MessageKey, string>> = { en, ru };
const plurals: Record<Lang, Record<PluralKey, PluralForms>> = { en: enPlural, ru: ruPlural };

/**
 * Язык системы, если окно на нём говорит: ru* — русский, остальное — английский. Берётся
 * при первом запуске (initSettings); WKWebView отдаёт только первый язык системы.
 */
export function systemLang(navigatorLanguage?: string): Lang {
  const nav = navigatorLanguage ?? (typeof navigator !== "undefined" ? navigator.language : "en");
  return nav.toLowerCase().startsWith("ru") ? "ru" : "en";
}

export type Params = Record<string, string | number>;

function interpolate(text: string, params?: Params): string {
  if (!params) return text;
  return text.replace(/\{(\w+)\}/g, (whole, name: string) => (name in params ? String(params[name]) : whole));
}

export function translate(lang: Lang, key: MessageKey, params?: Params): string {
  return interpolate(dictionaries[lang][key], params);
}

/** Множественное число: форма по Intl.PluralRules языка окна, {n} подставляется сам. */
export function translatePlural(lang: Lang, key: PluralKey, n: number, params?: Params): string {
  const forms = plurals[lang][key];
  const rule = new Intl.PluralRules(lang === "ru" ? "ru-RU" : "en-US").select(n);
  return interpolate(forms[rule] ?? forms.other, { n, ...params });
}

export interface I18n {
  lang: Lang;
  /** BCP 47 для Intl: числа с десятичной запятой в русском */
  locale: string;
  t: (key: MessageKey, params?: Params) => string;
  tp: (key: PluralKey, n: number, params?: Params) => string;
}

export function makeI18n(lang: Lang): I18n {
  return {
    lang,
    locale: lang === "ru" ? "ru-RU" : "en-US",
    t: (key, params) => translate(lang, key, params),
    tp: (key, n, params) => translatePlural(lang, key, n, params),
  };
}

const I18nContext = createContext<I18n>(makeI18n("en"));

export function I18nProvider({ lang, children }: { lang: Lang; children: ReactNode }) {
  const value = useMemo(() => makeI18n(lang), [lang]);
  return createElement(I18nContext.Provider, { value }, children);
}

export function useI18n(): I18n {
  return useContext(I18nContext);
}

/** Название языка по коду (для субтитров и дорожек); yt-dlp даёт английское. */
export function languageName(code: string, lang: Lang, fallback?: string | null): string {
  const base = code.replace(/-orig$/, "");
  try {
    const dn = new Intl.DisplayNames([lang], { type: "language" });
    const name = dn.of(base);
    if (name && name !== base) return capitalize(name, lang);
  } catch {
    // неизвестный код (например, «inh») — ниже вернём имя от yt-dlp
  }
  return fallback ?? code;
}

function capitalize(s: string, lang: Lang): string {
  return s.charAt(0).toLocaleUpperCase(lang) + s.slice(1);
}
