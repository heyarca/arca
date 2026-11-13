import { spawn } from "node:child_process";
export type Llm = (prompt: string, model: "haiku" | "sonnet") => Promise<string>;

export const claudeLlm: Llm = (prompt, model) => new Promise((resolve, reject) => {
  const p = spawn("claude", ["-p", prompt, "--model", model, "--output-format", "text"], { stdio: ["ignore", "pipe", "pipe"] });
  let out = "", err = "";
  p.stdout.on("data", (b) => (out += b)); p.stderr.on("data", (b) => (err += b));
  p.on("error", reject);
  p.on("close", (code) => (code === 0 ? resolve(out.trim()) : reject(new Error(`claude exit ${code}: ${err.slice(-500)}`))));
});
