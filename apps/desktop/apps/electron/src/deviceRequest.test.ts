import { expect, it, vi } from "vitest";
import { deviceRequest, ARCA_DEVICE_ORIGIN } from "./deviceRequest";

it("restricts the device credential to the Arca status endpoint", async () => {
  const transport = vi.fn(async () => new Response('{"linked":false}'));
  expect(await deviceRequest("status", "test.device", transport)).toEqual({ status: 200, body: '{"linked":false}' });
  expect(transport).toHaveBeenCalledWith(ARCA_DEVICE_ORIGIN + "/api/arca/me", {
    redirect: "error", headers: { "x-arca-device": "test.device" },
  });
  await expect(deviceRequest("mint", "test.device", transport)).rejects.toThrow();
  expect(transport).toHaveBeenCalledTimes(1);
});
