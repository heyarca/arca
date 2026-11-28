import ts from "typescript";
import { expect, it } from "vitest";

const sources = import.meta.glob<string>(["/src/**/*.{ts,tsx}", "!/src/test/**", "!/src/bindings.ts"], {
  eager: true, import: "default", query: "?raw",
});

it("keeps native IPC behind the generated bindings", () => {
  const violations: string[] = [];
  for (const [path, source] of Object.entries(sources)) {
    const tree = ts.createSourceFile(path, source, ts.ScriptTarget.Latest, true);
    const scan = (node: ts.Node) => {
      if (ts.isIdentifier(node) && node.text.startsWith("__TAURI")) violations.push(path);
      if (ts.isStringLiteral(node) && node.text.startsWith("@tauri-apps/")) {
        const declaration = node.parent;
        const imports = ts.isImportDeclaration(declaration) && declaration.importClause?.namedBindings;
        // Window identity is needed to scope the generated subscription, not to invoke a command.
        if (node.text !== "@tauri-apps/api/webviewWindow" || !imports || !ts.isNamedImports(imports) ||
            imports.elements.some((element) => (element.propertyName ?? element.name).text !== "getCurrentWebviewWindow")) {
          violations.push(`${path}: ${node.text}`);
        }
      }
      ts.forEachChild(node, scan);
    };
    scan(tree);
  }
  expect(Object.keys(sources)).toContain("/src/data/contract.ts");
  expect(violations).toEqual([]);
});
