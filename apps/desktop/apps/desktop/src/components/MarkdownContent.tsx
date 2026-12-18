import { parse, toPlainText } from "@arca/markdown/core";
import type { MarkdownVariant } from "@arca/markdown/core";
import { render } from "@arca/markdown/react";
import "@arca/markdown/react/style.css";
import { useMemo, useState } from "react";
import { useCodeHighlight } from "../data/codeHighlight";
import "../styles/chat-runs.css";
import type { RefObject } from "react";
import type { DesktopData } from "../data/contract";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";

export function MarkdownContent({ source, variant, contentLanguage, rootRef, data, onOpenFile }: {
  source: string;
  /** Opens a linked Markdown file (the side-panel viewer). */
  onOpenFile?: (path: string) => void;
  variant: MarkdownVariant;
  contentLanguage?: string | null;
  data: Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink">;
  rootRef?: RefObject<HTMLDivElement | null>;
}) {
  const { t } = useLanguage();
  const document = useMemo(() => parse(source, { profile: "arca" }), [source]);
  // An empty lang marks unknown content instead of inheriting the interface language.
  const lang = useMemo(() => contentLanguage ?? (/\p{Script=Hangul}/u.test(toPlainText(document, "search")) ? "ko" : ""),
    [contentLanguage, document]);
  const [error, setError] = useState<StringKey | null>(null);
  const highlightCode = useCodeHighlight(source);
  const run = async (action: () => Promise<void>, failure: StringKey) => {
    setError(null);
    try { await action(); }
    catch (error) {
      const kind = typeof error === "object" && error && "kind" in error ? error.kind : null;
      setError(kind === "clipboardUnavailable" ? "clipboardUnavailable" : kind === "invalidLink" ? "invalidLink" : failure);
    }
  };

  return (
    <>
      {render(document, variant, {
        lang, rootRef,
        labels: {
          copy: t("copyCode"), table: t("table"), code: t("code"),
          checkedTask: t("checked"), uncheckedTask: t("unchecked"),
        },
        onCopyCode: (payload) => run(() => data.copyMarkdownCode(payload), "copyError"),
        onOpenLink: (url) => run(() => data.openMarkdownLink(url), "linkError"),
        ...(onOpenFile ? { onOpenFile } : {}),
        ...(highlightCode ? { highlightCode } : {}),
      })}
      {error && <p role="alert">{t(error)}</p>}
    </>
  );
}
