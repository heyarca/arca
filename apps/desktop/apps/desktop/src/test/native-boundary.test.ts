import ts from "typescript";
import { expect, it } from "vitest";

const sources = import.meta.glob<string>(["/src/**/*.{ts,tsx}", "!/src/test/**", "!/src/bindings.ts"], {
  eager: true, import: "default", query: "?raw",
});

// Named native-API imports that exist to scope generated subscriptions, not to invoke
// commands: window identity and the Channel constructor.
const subscriptionImports = new Map([
  ["@tauri-apps/api/webviewWindow", ["getCurrentWebviewWindow"]],
  ["@tauri-apps/api/core", ["Channel"]],
]);

it("keeps native IPC behind the generated bindings", () => {
  const violations: string[] = [];
  for (const [path, source] of Object.entries(sources)) {
    const tree = ts.createSourceFile(path, source, ts.ScriptTarget.Latest, true);
    const scan = (node: ts.Node) => {
      if (ts.isIdentifier(node) && node.text.startsWith("__TAURI")) violations.push(path);
      if (ts.isStringLiteral(node) && node.text.startsWith("@tauri-apps/")) {
        const declaration = node.parent;
        const imports = ts.isImportDeclaration(declaration) && declaration.importClause?.namedBindings;
        const allowed = subscriptionImports.get(node.text);
        if (!allowed || !imports || !ts.isNamedImports(imports) ||
            imports.elements.some((element) => !allowed.includes((element.propertyName ?? element.name).text))) {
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
