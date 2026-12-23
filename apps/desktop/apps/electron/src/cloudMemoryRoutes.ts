// Only these exact requests may use the private window's memory routes.
export function memoryMethods(path: string): string[] | undefined {
  if (path === "/v3/memory/cloud") return ["GET", "PUT", "DELETE"];
  if (path === "/v3/memory/cloud/reads" || /^\/v3\/memory\/cloud\/export\?format=(md|json)$/.test(path)) return ["GET"];
  if (/^\/v3\/meetings\/[a-f0-9]{8}-(?:[a-f0-9]{4}-){3}[a-f0-9]{12}\/device-only$/.test(path)) return ["POST"];
}
