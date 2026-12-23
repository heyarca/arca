import { and, eq, isNull } from "drizzle-orm";
import { memoryAnswers, memoryRecords } from "@/lib/db/schema";
import { openKey, reject, route } from "@/lib/memory/http";
import { answerSchema } from "@/lib/memory/schemas";
import { seal, unseal } from "@/lib/memory/seal";

export const POST = route(answerSchema, async (ctx, answer) => {
  const { tx, owner, key } = ctx;
  if (!key) reject(409, "off");
  const dataKey = openKey(ctx);
  const { id, promiseId } = answer;
  const context = [owner, key.epoch, "answer", id];
  const [existing] = await tx.select().from(memoryAnswers)
    .where(and(eq(memoryAnswers.owner, owner), eq(memoryAnswers.id, id)));
  if (existing) {
    if (JSON.stringify(unseal(dataKey, context, existing.body)) !== JSON.stringify(answer)) reject(409, "conflict");
    return Response.json({ id });
  }
  const [promise] = await tx.select().from(memoryRecords).where(and(
    eq(memoryRecords.owner, owner), eq(memoryRecords.kind, "promise"),
    eq(memoryRecords.id, promiseId), isNull(memoryRecords.deletedAt),
  ));
  if (!promise?.body) reject(404, "promise");
  const { status } = unseal(dataKey, [owner, key.epoch, "promise", promiseId], promise.body);
  if (status !== "open" && status !== "snoozed") reject(409, "closed");
  await tx.insert(memoryAnswers).values({ owner, id, body: seal(dataKey, context, answer) });
  return Response.json({ id });
});
