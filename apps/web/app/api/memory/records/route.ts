import { audit, reject, route } from "@/lib/memory/http";
import { readRecords } from "@/lib/memory/records";
import { pageSchema } from "@/lib/memory/schemas";

export const GET = route(pageSchema, async (ctx, { epoch, after, limit }) => {
  if (!ctx.key) reject(409, "off");
  if (ctx.key.epoch !== epoch || after > ctx.key.change) reject(409, "epoch");
  const page = await readRecords(ctx, after, limit);
  await audit(ctx, "phone", page.records.length);
  return Response.json(page);
});
