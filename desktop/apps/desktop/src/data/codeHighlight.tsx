import { useEffect, useState } from "react";
import type { ReactNode } from "react";

type Hljs = typeof import("highlight.js").default;
let loading: Promise<Hljs> | null = null;
// Loaded the first time a message shows a fenced code block, so chat without code never pays for it.
const load = () => (loading ??= import("highlight.js/lib/common").then((m) => m.default));
const CACHE_LIMIT = 200;
const cache = new Map<string, string>();

const hasFence = (source: string) => /^ {0,3}(```|~~~)/m.test(source);

function tokens(engine: Hljs, code: string, language: string | null): string {
  const lang = language?.trim().split(/\s/)[0]?.toLowerCase();
  const key = `${lang ?? ""}\0${code}`;
  const hit = cache.get(key);
  if (hit !== undefined) return hit;
  // Large blocks are shown plain: highlighting them would stall a streaming reply.
  const html = code.length > 20_000 ? "" : lang && engine.getLanguage(lang) ? engine.highlight(code, { language: lang, ignoreIllegals: true }).value : "";
  if (cache.size >= CACHE_LIMIT) cache.delete(cache.keys().next().value!);
  cache.set(key, html);
  return html;
}

/// Syntax colors for fenced code (highlight.js, common languages). Returns null until the
/// highlighter has loaded or when the block names no known language; the block then stays plain.
export function useCodeHighlight(source: string): ((code: string, language: string | null) => ReactNode | null) | undefined {
  const [engine, setEngine] = useState<Hljs | null>(null);
  const wanted = hasFence(source);
  useEffect(() => {
    if (!wanted || engine) return;
    let live = true;
    void load().then((loaded) => { if (live) setEngine(loaded); }, () => undefined);
    return () => { live = false; };
  }, [wanted, engine]);
  if (!wanted || !engine) return undefined;
  return (code, language) => {
    // highlight.js escapes the code; the markup is only its token spans.
    const html = tokens(engine, code, language);
    return html ? <span className="hljs" dangerouslySetInnerHTML={{ __html: html }} /> : null;
  };
}
