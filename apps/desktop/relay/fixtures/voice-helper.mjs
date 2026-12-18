#!/usr/bin/env node
// Line protocol of the bundled Talk helper, using a deterministic local response.
import { createInterface } from "node:readline";
console.log(JSON.stringify({ ready: true }));
for await (const line of createInterface({ input: process.stdin })) {
  if (JSON.parse(line).text !== "Private voice utterance") process.exit(1);
  console.log(JSON.stringify({ delta: "Private voice reply" }));
  console.log(JSON.stringify({ done: true }));
}
