import type { DiffFile } from "../../data/harness";
import { useLanguage } from "../../strings/language";

const addedLine = (count: number) => `+${count}`;
const removedLine = (count: number) => `-${count}`;

function lineKind(line: string): "added" | "removed" | "meta" | "context" {
  if (line.startsWith("@@") || line.startsWith("diff ") || line.startsWith("index ")) return "meta";
  if (line.startsWith("+++") || line.startsWith("---")) return "meta";
  if (line.startsWith("+")) return "added";
  if (line.startsWith("-")) return "removed";
  return "context";
}

export function DiffViewer({ files }: { files: DiffFile[] }) {
  const { t } = useLanguage();
  return (
    <section className="run-diff" aria-label={t("changes")}>
      <h3>{t("changes")}</h3>
      <ul className="diff-files">
        {files.map((file) => (
          <li key={file.path} className="diff-file">
            <div className="diff-file-row">
              <code>{file.path}</code>
              <span className="diff-count" data-direction="added">{addedLine(file.additions)}</span>
              <span className="diff-count" data-direction="removed">{removedLine(file.deletions)}</span>
            </div>
            {file.patch !== null && <DiffPatch patch={file.patch} />}
          </li>
        ))}
      </ul>
    </section>
  );
}

function DiffPatch({ patch }: { patch: string }) {
  const lines = patch.split("\n");
  return (
    <pre className="diff-patch"><code>
      {lines.map((line, index) => <span key={index} className="diff-line" data-line={lineKind(line)}>{line}</span>)}
    </code></pre>
  );
}
