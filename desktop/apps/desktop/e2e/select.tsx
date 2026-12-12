// Visual proof for the BoardUI Select port: labelled, placeholder, small, disabled and long-list selects
// on the app's tokens. The shot script opens one with a real click. Params: theme=light|dark, lang=en|ko, zoom.
import { createRoot } from "react-dom/client";
import { useState } from "react";
import type { Key } from "react-aria-components";
import { Select, SelectItem } from "../src/components/Select";
import "../src/design/fonts.css";
import "../src/design/tokens.css";
import "../src/design/base.css";

const params = new URLSearchParams(location.search);
const ko = params.get("lang") === "ko";
document.documentElement.dataset.appearance = params.get("theme") === "dark" ? "dark" : "light";
document.documentElement.lang = ko ? "ko" : "en";
// Settings → Text size zooms the whole page the same way.
if (params.get("zoom")) document.documentElement.style.zoom = params.get("zoom")!;
const copy = ko
  ? { role: "역할", pick: "역할 선택", roles: ["관리자", "편집자", "뷰어"], language: "언어", languages: ["시스템 설정", "한국어", "English"],
    density: "밀도", densities: ["보통", "촘촘하게"], due: "마감", dues: ["마감 없음", "오늘", "내일", "다음 주"], year: "연도", locked: "잠긴 선택" }
  : { role: "Role", pick: "Select a role", roles: ["Admin", "Editor", "Viewer"], language: "Language", languages: ["Use system setting", "Korean", "English"],
    density: "Density", densities: ["Regular", "Compact"], due: "Due", dues: ["No due date", "Today", "Tomorrow", "Next week"], year: "Year", locked: "Locked choice" };
const years = Array.from({ length: 41 }, (_, i) => String(2000 + i));

function Fixture() {
  const [role, setRole] = useState<Key | null>(null);
  const [language, setLanguage] = useState<Key | null>("1");
  const [due, setDue] = useState<Key | null>("");
  return (
    <main style={{ display: "grid", gridTemplateColumns: "repeat(3, 200px)", gap: "28px 24px", alignContent: "start", padding: 32, minHeight: "100%", boxSizing: "border-box", background: "var(--bg)" }}>
      <Select label={copy.role} placeholder={copy.pick} selectedKey={role} onSelectionChange={setRole} data-shot="role">
        {copy.roles.map((r, i) => <SelectItem key={r} id={String(i)} textValue={r}>{r}</SelectItem>)}
      </Select>
      <Select label={copy.language} selectedKey={language} onSelectionChange={setLanguage} data-shot="language">
        {copy.languages.map((r, i) => <SelectItem key={r} id={String(i)} textValue={r}>{r}</SelectItem>)}
      </Select>
      <Select label={copy.year} defaultSelectedKey="2026" data-shot="year">
        {years.map((y) => <SelectItem key={y} id={y}>{y}</SelectItem>)}
      </Select>
      <Select label={copy.density} size="sm" defaultSelectedKey="0">
        {copy.densities.map((r, i) => <SelectItem key={r} id={String(i)} textValue={r}>{r}</SelectItem>)}
      </Select>
      <Select aria-label={copy.due} selectedKey={due} onSelectionChange={setDue} data-shot="due">
        {copy.dues.map((r, i) => <SelectItem key={r} id={i === 0 ? "" : String(i)} textValue={r} isDisabled={i === 3}>{r}</SelectItem>)}
      </Select>
      <Select label={copy.locked} isDisabled defaultSelectedKey="1">
        {copy.roles.map((r, i) => <SelectItem key={r} id={String(i)} textValue={r}>{r}</SelectItem>)}
      </Select>
    </main>
  );
}

createRoot(document.getElementById("root")!).render(<Fixture />);
document.fonts.ready.then(() => setTimeout(() => { document.body.dataset.ready = "1"; }, 200));
