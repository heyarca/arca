import { createContext, useContext, useEffect, useState } from "react";
import type { ReactNode } from "react";

export type Appearance = "system" | "light" | "dark";
const AppearanceContext = createContext<{ choice: Appearance; setChoice: (value: Appearance) => void } | null>(null);
const storageKey = "arcaAppearance";

export function AppearanceProvider({ children }: { children: ReactNode }) {
  const [choice, update] = useState<Appearance>(() => {
    const stored = localStorage.getItem(storageKey);
    return stored === "light" || stored === "dark" ? stored : "system";
  });
  useEffect(() => {
    if (choice === "system") delete document.documentElement.dataset.appearance;
    else document.documentElement.dataset.appearance = choice;
    return () => { delete document.documentElement.dataset.appearance; };
  }, [choice]);
  function setChoice(next: Appearance) {
    localStorage.setItem(storageKey, next);
    update(next);
  }
  return <AppearanceContext.Provider value={{ choice, setChoice }}>{children}</AppearanceContext.Provider>;
}

export function useAppearance() {
  const value = useContext(AppearanceContext);
  if (!value) throw new Error("AppearanceProvider is missing");
  return value;
}
