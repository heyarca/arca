// Lets `node --test` load app modules that use the tsconfig `@/*` alias and
// extensionless relative imports, the way Next's bundler does. Used only by
// the DB-backed tests (lib/people/store.test.ts); the pure-logic tests import
// with explicit relative paths and need no hook.
//
//   node --experimental-strip-types --import ./scripts/test-alias.mjs --test …

import { existsSync, statSync } from "node:fs";
import { registerHooks } from "node:module";
import { fileURLToPath, pathToFileURL } from "node:url";
import path from "node:path";

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

function resolveFile(base) {
  for (const candidate of [base, `${base}.ts`, `${base}.tsx`, path.join(base, "index.ts")]) {
    if (existsSync(candidate) && statSync(candidate).isFile()) return candidate;
  }
  return null;
}

registerHooks({
  resolve(specifier, context, nextResolve) {
    if (specifier.startsWith("@/")) {
      const file = resolveFile(path.join(ROOT, specifier.slice(2)));
      if (file) return { url: pathToFileURL(file).href, shortCircuit: true };
    }
    if ((specifier.startsWith("./") || specifier.startsWith("../")) && context.parentURL?.startsWith("file:")) {
      const parent = path.dirname(fileURLToPath(context.parentURL));
      const target = path.resolve(parent, specifier);
      if (!path.extname(target) || !existsSync(target)) {
        const file = resolveFile(target);
        if (file) return { url: pathToFileURL(file).href, shortCircuit: true };
      }
    }
    return nextResolve(specifier, context);
  },
});
