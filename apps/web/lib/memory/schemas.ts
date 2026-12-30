import { z } from "zod";

const text = (max: number) => z.string().min(1).max(max);
const id = text(128).regex(/^[a-zA-Z0-9_-][a-zA-Z0-9_.:-]*$/);
const instant = z.union([z.iso.datetime({ offset: true }).max(40), z.int().min(-62135596800000).max(253402300799999)]);
const timezone = text(80);
const due = z.union([
  z.strictObject({ day: z.iso.date(), timezone }),
  z.strictObject({ at: instant, timezone: timezone.optional() }),
]);

const base = { id, revision: z.int().nonnegative() };
const live = { ...base, wakeAt: instant.optional() };
const record = z.union([
  z.strictObject({ ...base, kind: z.enum(["person", "promise", "encounter", "claim"]), deleted: z.literal(true) }),
  z.discriminatedUnion("kind", [
    z.strictObject({ ...live, kind: z.literal("person"), body: z.strictObject({
      name: text(160), aliases: z.array(text(254)).max(32), role: text(160).optional(), org: text(160).optional(),
    }) }),
    z.strictObject({ ...live, kind: z.literal("promise"), body: z.strictObject({
      action: text(500), promisor: id, beneficiary: id.optional(),
      status: z.enum(["open", "snoozed", "done", "broken", "discarded"]),
      due: due.optional(), quote: text(200).optional(),
      source: z.strictObject({ title: text(240), at: instant }).optional(),
    }) }),
    z.strictObject({ ...live, kind: z.literal("encounter"), body: z.strictObject({
      at: instant, title: text(240).optional(), people: z.array(id).max(100), via: text(64),
    }) }),
    z.strictObject({ ...live, kind: z.literal("claim"), body: z.strictObject({
      subject: id, text: text(500), validFrom: instant.optional(),
    }) }),
  ]),
]);

export const syncSchema = z.strictObject({
  epoch: z.uuid(), records: z.array(record).max(200), acked: z.array(id).max(200).default([]),
});
export const answerSchema = z.strictObject({
  epoch: z.uuid().optional(), id, promiseId: id, action: z.enum(["done", "snooze", "drop"]), until: instant.optional(),
}).refine((a) => (a.action === "snooze") === (a.until !== undefined));

const counter = z.string().regex(/^\d{1,16}$/).pipe(z.coerce.number<string>().int().nonnegative());
export const pageSchema = z.strictObject({
  epoch: z.uuid(), after: counter.default(0), limit: counter.pipe(z.number().min(1).max(200)).default(100),
});
