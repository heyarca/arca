import { Buffer } from "node:buffer";
import { createHash } from "node:crypto";
import { readFileSync, accessSync, constants, realpathSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const scripts = path.dirname(fileURLToPath(import.meta.url));
const pin = "8bbdd3366783449884645243a5b77666cb00844b";
const patches = [
  "engine-git-card.patch", "engine-toolless.patch", "engine-subscription-recognition.patch",
  "engine-heap.patch", "engine-modules.patch", "engine-idle-readers.patch",
  "engine-codex-follow-through.patch", "engine-undo-turn-baseline.patch",
];

function fingerprint() {
  const hash = createHash("sha256");
  for (const data of [Buffer.from(pin), ...patches.flatMap(name => [Buffer.from(name), readFileSync(path.join(scripts, name))])]) {
    hash.update(`${data.length}:`).update(data);
  }
  return hash.digest("hex");
}

export function validateEngine(dir) {
  try {
    accessSync(path.join(dir, "t3"), constants.X_OK);
    if (!readFileSync(path.join(dir, "binMain.mjs")).length) throw new Error();
    for (const [file, expected] of Object.entries({
      REVISION: pin, ARCA_GIT_CARD: "1", ARCA_TOOLLESS: "2",
      ARCA_CODEX_FOLLOW_THROUGH: "1", ARCA_UNDO_TURN_START: "1", ARCA_PATCH_SET: fingerprint(),
    })) {
      if (readFileSync(path.join(dir, file), "utf8").trim() !== expected) throw new Error();
    }
  } catch {
    throw new Error("Rebuild the bundled engine for the current patch set with scripts/build-engine.sh.");
  }
}

if (process.argv[1] && realpathSync(process.argv[1]) === fileURLToPath(import.meta.url)) {
  switch (process.argv[2]) {
    case "pin": console.log(pin); break;
    case "patches": console.log(patches.join("\n")); break;
    case "fingerprint": console.log(fingerprint()); break;
    case "check": validateEngine(process.argv[3]); break;
    default: throw new Error("Expected pin, patches, fingerprint, or check.");
  }
}
