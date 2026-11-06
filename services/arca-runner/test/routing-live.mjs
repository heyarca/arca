import { readFileSync } from "node:fs";
import { route } from "../src/router.ts";
import { claudeLlm } from "../src/llm.ts";
const P = JSON.parse(readFileSync(new URL("./fixtures/projects.json", import.meta.url)));
const items = JSON.parse(readFileSync(new URL("./fixtures/routing.json", import.meta.url)));
const rs = await Promise.all(items.map((it) => route(it.text, P, claudeLlm).catch((e) => ({ projectId: "ERR", err: String(e) }))));
let ok = 0;
items.forEach((it, i) => { if (rs[i].projectId === it.projectId) ok++; else console.log("MISS", it.text, "expected", it.projectId, "got", JSON.stringify(rs[i])); });
console.log(`accuracy ${ok}/${items.length}`); process.exit(ok / items.length >= 0.9 ? 0 : 1);
