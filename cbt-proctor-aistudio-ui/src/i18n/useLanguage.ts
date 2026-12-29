import { useEffect, useState } from "react";
import idDict from "./id.json";
import enDict from "./en.json";

export type UiLang = "id" | "en";
export type I18nStrings = typeof idDict;

function detectInitialLang(): UiLang {
  try {
    const saved = localStorage.getItem("cbt_ui_lang");
    if (saved === "id" || saved === "en") return saved;
  } catch {
    // ignore storage errors
  }
  const browser = typeof navigator !== "undefined" ? navigator.language.toLowerCase() : "id";
  return browser.startsWith("en") ? "en" : "id";
}

export function useLanguage() {
  const [lang, setLangState] = useState<UiLang>(detectInitialLang);

  useEffect(() => {
    document.documentElement.lang = lang;
    try {
      localStorage.setItem("cbt_ui_lang", lang);
    } catch {
      // ignore storage errors
    }
  }, [lang]);

  const setLang = (next: UiLang) => setLangState(next);
  const t: I18nStrings = lang === "en" ? enDict : idDict;
  return { lang, setLang, t };
}
