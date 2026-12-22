import { Fragment, useCallback, useMemo, useRef } from "react";
import type { CSSProperties, ReactNode } from "react";
import { projectVariant } from "../core/index.js";
import type {
  BlockNode, InlineNode, MarkdownDocument, MarkdownVariant, ProjectionKey, SourceNode, TextRun,
} from "../core/index.js";
import { projectMarks, SelectableRun } from "./highlight.js";
import { FileLink, MarkdownLink } from "./link.js";
import { markdownFilePath } from "../core/index.js";
import { PreserveSelection } from "./preserve-selection.js";
import { ScrollRegion } from "./scroll-region.js";
import { mountedRoots } from "./selection.js";
import type { RenderHooks } from "./types.js";

export function render(document: MarkdownDocument, variant: MarkdownVariant, hooks: RenderHooks): ReactNode {
  return <Markdown document={document} variant={variant} hooks={hooks} />;
}

function Markdown({ document, variant, hooks }: {
  readonly document: MarkdownDocument;
  readonly variant: MarkdownVariant;
  readonly hooks: RenderHooks;
}) {
  const projection = useMemo(() => projectVariant(document, variant), [document, variant]);
  const { rootRef, mapping, highlights } = hooks;
  const internalRoot = useRef<HTMLDivElement>(null);
  const marks = useMemo(() => projection.kind !== "compact" && mapping && highlights
    ? projectMarks(mapping, highlights) : null, [projection.kind, mapping, highlights]);
  const ref = useCallback((element: HTMLDivElement | null) => {
    if (!element) return;
    internalRoot.current = element;
    if (rootRef) rootRef.current = element;
    if (variant !== "compact") mountedRoots.set(element, { document, mapping });
    return () => {
      internalRoot.current = null;
      if (rootRef?.current === element) rootRef.current = null;
      mountedRoots.delete(element);
    };
  }, [document, mapping, rootRef, variant]);

  const { labels, onCopyCode, onOpenLink, onOpenFile, resolveImage, highlightCode } = hooks;
  const renderRun = (run: TextRun) => (
    <SelectableRun run={run} marks={marks?.get(run.id)} label={highlights?.label} />
  );
  const inlines = (nodes: readonly InlineNode[]): ReactNode => nodes.map((node) => (
    <Fragment key={nodeKey(node)}>
      {inline(node)}
    </Fragment>
  ));

  function inline(node: InlineNode): ReactNode {
    switch (node.kind) {
      case "imageAlt": {
        const src = document.imageSources?.[node.run.id];
        const url = src && resolveImage ? resolveImage(src) : null;
        return url ? <img className="arca-markdown-image" src={url} alt={node.run.text} loading="lazy" /> : renderRun(node.run);
      }
      case "text":
      case "html":
      case "math":
      case "break": return renderRun(node.run);
      case "inlineCode": {
        const path = onOpenFile ? markdownFilePath(node.run.text.trim()) : null;
        const code = <code>{renderRun(node.run)}</code>;
        return path && onOpenFile ? <FileLink path={path} open={onOpenFile}>{code}</FileLink> : code;
      }
      case "emphasis": return <em>{inlines(node.children)}</em>;
      case "strong": return <strong>{inlines(node.children)}</strong>;
      case "strike": return <del>{inlines(node.children)}</del>;
      case "link": {
        // Agents link to the files they made or changed. A document only links to other documents.
        const opens = variant === "chat" || node.target.kind !== "file" || markdownFilePath(node.target.path);
        return <MarkdownLink target={node.target} open={onOpenLink} openFile={opens ? onOpenFile : undefined}>{inlines(node.children)}</MarkdownLink>;
      }
    }
  }

  const blocks = (nodes: readonly BlockNode[]): ReactNode => nodes.map((node) => (
    <Fragment key={nodeKey(node)}>
      {block(node)}
    </Fragment>
  ));

  function block(node: BlockNode): ReactNode {
    switch (node.kind) {
      case "heading": {
        const Heading = `h${node.level}` as const;
        return <Heading>{inlines(node.children)}</Heading>;
      }
      case "paragraph": return <p>{inlines(node.children)}</p>;
      case "literal": return <p>{renderRun(node.run)}</p>;
      case "quote": return <blockquote>{blocks(node.blocks)}</blockquote>;
      case "thematicBreak": return <hr />;
      case "list": {
        const List = node.ordered ? "ol" : "ul";
        return (
          <List start={node.ordered ? (node.start ?? undefined) : undefined}>
            {node.items.map((item) => (
              <li key={item.sourceUtf16.start}>
                {item.checked === null ? blocks(item.blocks) : (
                  <div className="arca-markdown-task">
                    <input
                      data-markdown-decoration=""
                      type="checkbox"
                      disabled
                      checked={item.checked}
                      aria-label={item.checked ? labels.checkedTask : labels.uncheckedTask}
                    />
                    <div>{blocks(item.blocks)}</div>
                  </div>
                )}
              </li>
            ))}
          </List>
        );
      }
      case "table": return (
        <ScrollRegion className="arca-markdown-table" label={labels.table}>
          <table style={{ "--arca-markdown-columns": node.header.length } as CSSProperties}>
            <thead>
              <tr>
                {node.header.map((cell, index) => (
                  <th key={index} scope="col" data-align={node.align[index]}>{inlines(cell.children)}</th>
                ))}
              </tr>
            </thead>
            <tbody>
              {node.rows.map((row, rowIndex) => (
                <tr key={rowIndex}>
                  {node.header.map((_, index) => (
                    <td key={index} data-align={node.align[index]}>{inlines(row[index]?.children ?? [])}</td>
                  ))}
                </tr>
              ))}
            </tbody>
          </table>
        </ScrollRegion>
      );
      case "code": return (
        <div className="arca-markdown-code">
          {projection.kind !== "compact" && projection.showCodeHeader && (
            <div className="arca-markdown-code-header" data-markdown-decoration="">
              <span>{node.info ?? labels.code}</span>
              {onCopyCode && <button type="button" onClick={(event) => {
                event.stopPropagation();
                void onCopyCode(node.copyText);
              }}>{labels.copy}</button>}
            </div>
          )}
          <ScrollRegion className="arca-markdown-code-scroll" label={labels.code}>
            <pre><code>{highlightCode?.(node.run.text, node.info) ?? renderRun(node.run)}</code></pre>
          </ScrollRegion>
        </div>
      );
    }
  }

  return (
    <PreserveSelection key={revisionKey(mapping?.projection.key)} root={internalRoot} mapping={mapping} marks={marks}>
      <div ref={ref} data-markdown-root="" className={`arca-markdown arca-markdown-${projection.kind}`} lang={hooks.lang}>
        {projection.kind === "compact" ? projection.text : blocks(projection.blocks)}
      </div>
    </PreserveSelection>
  );
}

// Replacing a committed revision must also replace its live DOM range endpoints.
function revisionKey(key: ProjectionKey | undefined) {
  return key && JSON.stringify([key.profile, key.collection, key.thread, key.message, key.sourceRevision, key.projectionVersion]);
}

function nodeKey(node: SourceNode & { readonly kind: string }) {
  return `${node.kind}:${node.sourceUtf16.start}`;
}
