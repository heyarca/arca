import { writeFileSync } from "node:fs";
import { min, fullName, vcardPath } from "./profile.mjs";

const escape = value => value.replaceAll("\\", "\\\\").replaceAll("\n", "\\n")
  .replaceAll(";", "\\;").replaceAll(",", "\\,");
const lines = [
  "BEGIN:VCARD", "VERSION:3.0",
  `N:${escape(min.familyName)};${escape(min.givenName)};;;`, `FN:${escape(fullName)}`,
  `ORG:${escape(min.organization)}`, `TITLE:${escape(min.role)}`,
  `TEL;TYPE=CELL:${min.phone}`, `EMAIL:${min.email}`,
  `URL:https://www.instagram.com/${min.instagram}/`, `URL:${min.linkedIn}`, `URL:${min.x}`,
  "END:VCARD", "",
];
writeFileSync(new URL(`..${vcardPath}`, import.meta.url), lines.join("\r\n"));
