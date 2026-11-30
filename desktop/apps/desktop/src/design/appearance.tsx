import { createContext, useContext, useEffect, useLayoutEffect, useState } from "react";
import type { ReactNode } from "react";
import { applyChatColor, readChatColor, writeChatColor } from "./chatColor";

export type Appearance = "system" | "light" | "dark";
const AppearanceContext = createContext<{
  choice: Appearance; setChoice: (value: Appearance) => void;
  colorId: string; setColorId: (id: string) => void;
} | null>(null);
const storageKey = "arcaAppearance";

export function AppearanceProvider({ children }: { children: ReactNode }) {
  const [choice, update] = useState<Appearance>(() => {
    const stored = localStorage.getItem(storageKey);
    return stored === "light" || stored === "dark" ? stored : "system";
  });
  const [colorId, updateColor] = useState(readChatColor);
  useEffect(() => {
    if (choice === "system") delete document.documentElement.dataset.appearance;
    else document.documentElement.dataset.appearance = choice;
    return () => { delete document.documentElement.dataset.appearance; };
  }, [choice]);
  // Before paint, so a saved color never flashes the default bubble.
  useLayoutEffect(() => {
    applyChatColor(colorId);
    return () => applyChatColor(null);
  }, [colorId]);
  function setChoice(next: Appearance) {
    localStorage.setItem(storageKey, next);
    update(next);
  }
  function setColorId(next: string) {
    writeChatColor(next);
    updateColor(next);
  }
  return <AppearanceContext.Provider value={{ choice, setChoice, colorId, setColorId }}>{children}</AppearanceContext.Provider>;
}

export function useAppearance() {
  const value = useContext(AppearanceContext);
  if (!value) throw new Error("AppearanceProvider is missing");
  return value;
}
