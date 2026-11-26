import tseslint from "typescript-eslint";

export default [
  { ignores: ["coverage/"] },
  ...tseslint.configs.recommended,
];
