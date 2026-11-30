import type { ChatDiff } from "../data/contract";

export interface PatchLine { text: string; old?: number; next?: number }
export interface FilePatch { path: string; additions: number; deletions: number; lines: PatchLine[] }

// Git quotes non-ASCII bytes and control characters in paths using C string escapes.
function unquote(path: string): string {
  if (!path.startsWith('"')) return path;
  const escapes: Record<string, number> = { a: 7, b: 8, t: 9, n: 10, v: 11, f: 12, r: 13, '"': 34, "\\": 92 };
  const encoded = new TextEncoder();
  const bytes: number[] = [];
  for (const match of path.slice(1, -1).matchAll(/\\([0-7]{3}|.)|[^\\]+/gu)) {
    if (match[1]) bytes.push(escapes[match[1]] ?? parseInt(match[1], 8));
    else for (const byte of encoded.encode(match[0])) bytes.push(byte);
  }
  return new TextDecoder().decode(Uint8Array.from(bytes));
}

export function parsePatch(diff: ChatDiff, fallback: string): { files: FilePatch[]; truncated: boolean } {
  const files: FilePatch[] = [];
  let truncated = false;
  for (const { prefix, patch } of [{ prefix: "", patch: diff.diff }, ...diff.repositories.map(r => ({ prefix: r.relativePath, patch: r.diff }))]) {
    let file: FilePatch | undefined;
    let old: number | undefined;
    let next = 0;
    const qualify = (name: string) => prefix && prefix !== "." ? prefix + "/" + name : name;
    const lines = patch.split("\n");
    if (!lines.at(-1)) lines.pop();
    for (const text of lines) {
      if (text === "[truncated]") { truncated = true; continue; }
      if (text.startsWith("diff --git ") || !file) {
        const names = /^diff --git (?:"(?:\\.|[^"])*"|a\/.*?) ("(?:\\.|[^"])*"|b\/.*)$/.exec(text);
        file = { path: qualify(names?.[1] ? unquote(names[1]).replace(/^b\//, "") : fallback), additions: 0, deletions: 0, lines: [] };
        files.push(file);
        old = undefined;
        if (names) continue;
      }
      const hunk = /^@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/.exec(text);
      const row: PatchLine = { text };
      if (hunk) { old = Number(hunk[1]); next = Number(hunk[2]); }
      else if (old !== undefined) {
        if (text.startsWith("-")) { row.old = old++; file.deletions++; }
        else if (text.startsWith("+")) { row.next = next++; file.additions++; }
        else if (text.startsWith(" ")) { row.old = old++; row.next = next++; }
      } else if (/^(?:--- |\+\+\+ )/.test(text)) {
        const path = unquote(text.slice(4).split("\t", 1)[0] ?? "");
        if (path !== "/dev/null") file.path = qualify(path.replace(/^[ab]\//, ""));
        continue;
      } else if (text.startsWith("index ")) continue;
      else if (text.startsWith("rename to ")) file.path = qualify(unquote(text.slice(10)));
      file.lines.push(row);
    }
  }
  return { files, truncated };
}
