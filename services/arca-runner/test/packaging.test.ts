import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

test("LaunchAgent renderer expands actual paths and escapes XML without installing", () => {
  const render = fileURLToPath(new URL("../launchd/render.mjs", import.meta.url));
  const xml = execFileSync(process.execPath, [render], { env: { NODE_ENV: "test", HOME: "/synthetic/a&b<operator>" }, encoding: "utf8" });
  assert.ok(xml.includes(`<string>${process.execPath}</string>`));
  assert.match(xml, /<string>\/synthetic\/a&amp;b&lt;operator&gt;\/Library\/Logs\/arca-max-runner\.log<\/string>/);
  assert.match(xml, /<string>\/[^<>]+\/services\/arca-runner\/src\/main\.ts<\/string>/);
  assert.doesNotMatch(xml, /__(?:NODE|ENTRY|LOG)__/);
});

test("the Orca spike waits for the actual starting HEAD to change", (t) => {
  const directory = mkdtempSync(join(tmpdir(), "arca-spike-"));
  t.after(() => rmSync(directory, { recursive: true, force: true }));
  writeFileSync(join(directory, "sleep"), "#!/bin/sh\nexit 0\n", { mode: 0o700 });
  writeFileSync(join(directory, "git"), `#!/bin/sh
case "$3" in
  rev-parse)
    if [ -e "$STATE.unchanged" ]; then
      echo new-commit
    elif [ -e "$STATE" ]; then
      : > "$STATE.unchanged"
      echo existing-head
    else
      : > "$STATE"
      echo existing-head
    fi ;;
  log) [ "$6" = new-commit ] && echo reviewed-commit ;;
  *) exit 2 ;;
esac
`, { mode: 0o700 });
  const watcher = fileURLToPath(new URL("../../../scripts/max-spike/orca.sh", import.meta.url));
  const result = execFileSync("/bin/sh", [watcher, "/synthetic/worktree"], { env: { NODE_ENV: "test", PATH: directory, STATE: join(directory, "called") }, encoding: "utf8" });
  assert.match(result, /from existing-head/);
  assert.match(result, /reviewed-commit/);
});
