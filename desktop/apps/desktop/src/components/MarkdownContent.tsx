import { parse } from "@arca/markdown/core";
import type { MarkdownVariant } from "@arca/markdown/core";
import { render } from "@arca/markdown/react";
import "@arca/markdown/react/style.css";
import { useMemo, useState } from "react";
import type { RefObject } from "react";
import type { DesktopData } from "../data/contract";
import type { StringKey } from "../strings/catalog";
import { useLanguage } from "../strings/language";

export function MarkdownContent({ source, variant, rootRef, data }: {
  source: string;
  variant: MarkdownVariant;
  data: Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink">;
  rootRef?: RefObject<HTMLDivElement | null>;
}) {
  const { lang, t } = useLanguage();
  const document = useMemo(() => parse(source, { profile: "arca" }), [source]);
  const [error, setError] = useState<StringKey | null>(null);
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
      })}
      {error && <p role="alert">{t(error)}</p>}
    </>
  );
}
