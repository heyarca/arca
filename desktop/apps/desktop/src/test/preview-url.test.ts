import { expect, it } from "vitest";
import { previewAddress, previewUrl, terminalUrlDetector } from "../components/previewUrl";

it("accepts explicit loopback origins and manual ports", () => {
  expect(previewAddress(" 5173 ")).toBe("http://localhost:5173/");
  expect(previewUrl("https://127.0.0.1:8443/app?q=a#one")).toBe("https://127.0.0.1:8443/app?q=a#one");
  for (const input of ["0", "65536", "http://localhost.example:3000", "https://localhost@remote.test",
    "http://127.1", "http://2130706433", "https://user@localhost:8080", "file:///tmp/test", "http://localhost\\@elsewhere"]) {
    expect(previewAddress(input)).toBeNull();
  }
});

it("recognizes a split, colored server address and ignores host suffixes", () => {
  const detect = terminalUrlDetector();
  expect(detect("https://localhost.test:4321 http://local")).toBeNull();
  expect(detect("host:\x1b[32m5173\x1b[0m/app\n")).toBe("http://localhost:5173/app");
  expect(detect("Ready http://127.0.0.1:4201/\r\n")).toBe("http://127.0.0.1:4201/");
});
