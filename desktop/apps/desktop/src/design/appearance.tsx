import { createContext, useContext, useEffect, useLayoutEffect, useState } from "react";
import type { ReactNode } from "react";
import { applyChatColor, readChatColor, writeChatColor } from "./chatColor";
import { characterHue, DEFAULT_CHARACTER_ID, readCharacterColor, writeCharacterColor } from "./characterColor";
import { applyTypography, loadTypography, saveTypography, type Typography } from "./typography";

export type Appearance = "system" | "light" | "dark";
const AppearanceContext = createContext<{
  choice: Appearance; setChoice: (value: Appearance) => void;
  colorId: string; setColorId: (id: string) => void;
  characterId: string; setCharacterId: (id: string) => void;
  typography: Typography; setTypography: (value: Typography) => void;
} | null>(null);
const storageKey = "arcaAppearance";

export function AppearanceProvider({ children }: { children: ReactNode }) {
  const [choice, update] = useState<Appearance>(() => {
    const stored = localStorage.getItem(storageKey);
    return stored === "light" || stored === "dark" ? stored : "system";
  });
  const [colorId, updateColor] = useState(readChatColor);
  // Read synchronously, so the first paint already draws the saved character color.
  const [characterId, updateCharacter] = useState(readCharacterColor);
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
  useLayoutEffect(() => {
    const root = document.documentElement;
    root.style.setProperty("--character-glow", characterHue(characterId));
    return () => { root.style.removeProperty("--character-glow"); };
  }, [characterId]);
  const [typography, updateTypography] = useState(loadTypography);
  useLayoutEffect(() => {
    applyTypography(typography);
    return () => applyTypography({ ...typography, zoom: 100, codeSize: 12.5, family: "arca", codeFamily: "system", motion: "system" });
  }, [typography]);
  function setTypography(next: Typography) {
    saveTypography(next);
    updateTypography(next);
  }
  function setChoice(next: Appearance) {
    localStorage.setItem(storageKey, next);
    update(next);
  }
  function setColorId(next: string) {
    writeChatColor(next);
    updateColor(next);
  }
  function setCharacterId(next: string) {
    writeCharacterColor(next);
    updateCharacter(next);
  }
  return <AppearanceContext.Provider value={{ choice, setChoice, colorId, setColorId, characterId, setCharacterId, typography, setTypography }}>{children}</AppearanceContext.Provider>;
}

export function useAppearance() {
  const value = useContext(AppearanceContext);
  if (!value) throw new Error("AppearanceProvider is missing");
  return value;
}

/** The character color; outside the provider (isolated component tests) the art stays as drawn. */
export function useCharacterId() {
  return useContext(AppearanceContext)?.characterId ?? DEFAULT_CHARACTER_ID;
}
