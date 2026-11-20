import { readFileSync } from "node:fs";
import { homedir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const template = readFileSync(new URL("./app.heyarca.max.runner.plist.in", import.meta.url), "utf8");
const paths = {
  "__NODE__": process.execPath,
  "__ENTRY__": fileURLToPath(new URL("../src/main.ts", import.meta.url)),
  "__LOG__": join(homedir(), "Library", "Logs", "arca-max-runner.log"),
};
const entities = { "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;", "'": "&apos;" };
process.stdout.write(template.replace(/__(?:NODE|ENTRY|LOG)__/g, (key) => paths[key].replace(/[&<>"']/g, (ch) => entities[ch])));
