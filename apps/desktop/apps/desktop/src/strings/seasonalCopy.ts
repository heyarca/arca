import { useMemo } from "react";
import { useLanguage } from "./language";

// The seasonal effect's words. en.json and ko.json are being edited by several slices at once, so
// these live beside them like connectCopy.ts: `satisfies` makes a key missing in either language a
// type error. Korean is short spoken 해요체. Fold into the catalogs when those files are quiet.

const en = {
  appearance: "Appearance",
  effects: "Seasonal effects",
  effectsNote: "A light touch along the top of the message box that follows the season. It stays still when Reduce motion is on.",
  season: "Season",
  auto: "Automatic",
  spring: "Spring",
  summer: "Summer",
  autumn: "Autumn",
  winter: "Winter",
} as const;

const ko = {
  appearance: "외관",
  effects: "계절 효과",
  effectsNote: "입력창 윗부분에 계절에 맞는 장식이 잔잔하게 나타나요. 움직임 줄이기를 켜면 움직이지 않아요.",
  season: "계절",
  auto: "자동",
  spring: "봄",
  summer: "여름",
  autumn: "가을",
  winter: "겨울",
} as const satisfies Record<keyof typeof en, string>;

export type SeasonalCopyKey = keyof typeof en;

export function useSeasonalCopy() {
  const { lang } = useLanguage();
  return useMemo(() => (key: SeasonalCopyKey): string => (lang === "ko" ? ko : en)[key], [lang]);
}
