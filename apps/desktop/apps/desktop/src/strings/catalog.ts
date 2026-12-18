import en from "./en.json";
import ko from "./ko.json";

export type Language = "ko" | "en";
export type LanguageChoice = Language | "system";
export type StringKey = keyof typeof en;
export type Translate = (key: StringKey) => string;
type ExactCatalog<C> = Record<StringKey, string> & Record<Exclude<keyof C, StringKey>, never>;

export const catalogs: Record<Language, ExactCatalog<typeof ko>> = { en, ko };
export const locale: Record<Language, string> = { ko: "ko-KR", en: "en-US" };

export function resolveLanguage(choice: LanguageChoice, systemLanguage: string): Language {
  if (choice !== "system") return choice;
  return systemLanguage.toLowerCase().split("-")[0] === "ko" ? "ko" : "en";
}
