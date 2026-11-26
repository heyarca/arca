import type { ReactNode, Ref } from "react";
import type { DesktopData } from "../data/contract";

type Variant = "chat" | "wiki" | "compact";

// Until the Markdown workspace package is integrated, render its source as inert text.
export function MarkdownContent({ source, variant, rootRef }: {
  source: string;
  variant: Variant;
  data: Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink">;
  rootRef?: Ref<HTMLDivElement>;
}): ReactNode {
  return <div className={`markdown markdown-${variant} markdown-source`} ref={rootRef}>{source}</div>;
}
