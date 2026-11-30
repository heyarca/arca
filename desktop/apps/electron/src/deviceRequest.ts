// Only the two device-flow operations can leave the packaged renderer. File
// origins cannot fetch the cloud endpoints directly under the browser's CORS policy.
export const ARCA_DEVICE_ORIGIN = "https://arca-the-zone-bio.vercel.app";
export type DeviceOperation = "mint" | "status";
export type DeviceResponse = { status: number; body: string };

export async function deviceRequest(operation: DeviceOperation, token?: string, transport: typeof fetch = fetch): Promise<DeviceResponse> {
  let response: Response;
  if (operation === "mint" && token === undefined) {
    response = await transport(ARCA_DEVICE_ORIGIN + "/api/arca/device", { method: "POST", redirect: "error" });
  } else if (operation === "status" && typeof token === "string" && token.length < 1024 && /^[A-Za-z0-9_.-]+$/.test(token)) {
    response = await transport(ARCA_DEVICE_ORIGIN + "/api/arca/me", { headers: { "x-arca-device": token }, redirect: "error" });
  } else {
    throw new Error("invalid device operation");
  }
  return { status: response.status, body: await response.text() };
}
