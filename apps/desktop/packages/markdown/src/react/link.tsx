import type { KeyboardEvent, MouseEvent, ReactNode } from "react";
import { validateMarkdownLink } from "../core/index.js";
import type { MarkdownLinkTarget } from "../core/index.js";
import type { RenderHooks } from "./types.js";

function cancel(event: MouseEvent | KeyboardEvent) {
  event.preventDefault();
  event.stopPropagation();
}

function modified(event: MouseEvent | KeyboardEvent) {
  return event.altKey || event.ctrlKey || event.metaKey || event.shiftKey;
}

/** A file link: a button-like span that hands the path to the host. */
export function FileLink({ path, open, children }: { readonly path: string; readonly open: (path: string) => void; readonly children: ReactNode }) {
  return (
    <span className="arca-markdown-link arca-markdown-file" role="link" tabIndex={0} title={path}
      onClick={(event) => { cancel(event); if (event.button === 0 && !modified(event)) open(path); }}
      onKeyDown={(event) => { if (event.key === "Enter") { cancel(event); if (!event.repeat) open(path); } }}>
      {children}
    </span>
  );
}

export function MarkdownLink({ target, open, openFile, children }: {
  readonly target: MarkdownLinkTarget;
  readonly open: RenderHooks["onOpenLink"];
  readonly openFile?: RenderHooks["onOpenFile"];
  readonly children: ReactNode;
}) {
  if (target.kind === "file") return openFile ? <FileLink path={target.path} open={openFile}>{children}</FileLink> : children;
  if (!open || target.kind !== "external") return children;
  const allowed = validateMarkdownLink(target.url);
  if (allowed.kind !== "external") return children;

  // No href, so the WebView never treats a destination as its own navigation target.
  return (
    <span
      className="arca-markdown-link"
      role="link"
      tabIndex={0}
      onClick={(event) => {
        cancel(event);
        if (event.button === 0 && !modified(event)) {
          const selection = event.currentTarget.ownerDocument.getSelection();
          const isSelecting = selection && selection.rangeCount > 0 && !selection.isCollapsed &&
            selection.getRangeAt(0).intersectsNode(event.currentTarget);
          if (!isSelecting) void open(allowed.url, allowed.kind);
        }
      }}
      onAuxClick={cancel}
      onContextMenu={cancel}
      onKeyDown={(event) => {
        if (event.key !== "Enter") return;
        cancel(event);
        if (!event.repeat && !modified(event)) void open(allowed.url, allowed.kind);
      }}
      onKeyUp={(event) => { if (event.key === "Enter") cancel(event); }}
    >
      {children}
    </span>
  );
}
