import { createContext, useContext, useEffect, useState } from "react";
import type { ReactNode } from "react";
import { catalogs, resolveLanguage } from "./catalog";
import type { Language, LanguageChoice, Translate } from "./catalog";

const storageKey = "appLanguage";
const labels = catalogs.en;
const LanguageContext = createContext<{
  choice: LanguageChoice;
  lang: Language;
  setChoice: (choice: LanguageChoice) => void;
  t: Translate;
}>({ choice: "system", lang: "en", setChoice: () => {}, t: (key) => labels[key] });

export function useLanguage() {
  return useContext(LanguageContext);
}

function readChoice(): LanguageChoice {
  const stored = localStorage.getItem(storageKey);
  return stored === "ko" || stored === "en" ? stored : "system";
}

export function LanguageProvider({ children }: { children: ReactNode }) {
  const [choice, setChoice] = useState(readChoice);
  const [systemLanguage, setSystemLanguage] = useState(() => navigator.language);
  const lang = resolveLanguage(choice, systemLanguage);

  useEffect(() => {
    const update = () => setSystemLanguage(navigator.language);
    window.addEventListener("languagechange", update);
    return () => window.removeEventListener("languagechange", update);
  }, []);

  useEffect(() => {
    document.documentElement.lang = lang;
    document.title = catalogs[lang].product;
  }, [lang]);

  return (
    <LanguageContext.Provider value={{ choice, lang, t: (key) => catalogs[lang][key], setChoice: (next) => {
      localStorage.setItem(storageKey, next);
      setChoice(next);
    } }}>
      {children}
    </LanguageContext.Provider>
  );
}
