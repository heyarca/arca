import { URL, fileURLToPath } from "node:url";
import { config as base } from "./wdio.conf.mjs";
export const config = { ...base, specs: [fileURLToPath(new URL("./ui-parity.spec.mjs", import.meta.url))] };
