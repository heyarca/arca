import js from "@eslint/js";
import tseslint from "typescript-eslint";

const labels = new Set(["alt", "aria-label", "aria-description", "placeholder", "title"]);

function isLiteralCopy(node) {
  if (node?.type === "Literal") return typeof node.value === "string" && node.value.trim() !== "";
  return node?.type === "TemplateLiteral" && node.expressions.length === 0 &&
    node.quasis[0].value.cooked?.trim() !== "";
}

const catalogCopy = {
  meta: {
    type: "problem",
    schema: [],
    messages: { literal: "Read user-visible text from the string catalog." },
  },
  create(context) {
    const report = (node) => context.report({ node, messageId: "literal" });
    return {
      JSXText(node) {
        if (node.value.trim()) report(node);
      },
      JSXExpressionContainer(node) {
        if (node.parent.type !== "JSXAttribute" && isLiteralCopy(node.expression)) report(node);
      },
      JSXAttribute(node) {
        if (node.name.type !== "JSXIdentifier" || !labels.has(node.name.name)) return;
        const value = node.value?.type === "JSXExpressionContainer" ? node.value.expression : node.value;
        if (isLiteralCopy(value)) report(node);
      },
    };
  },
};

export default [
  { ignores: ["dist/**", "src-tauri/**", "src/bindings.ts"] },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  {
    files: ["e2e/**/*.mjs"],
    languageOptions: { globals: { document: "readonly", it: "readonly", MouseEvent: "readonly", process: "readonly", window: "readonly" } },
  },
  {
    files: ["src/**/*.tsx"],
    ignores: ["**/*.test.tsx"],
    plugins: { arca: { rules: { "catalog-copy": catalogCopy } } },
    rules: { "arca/catalog-copy": "error" },
  },
];
