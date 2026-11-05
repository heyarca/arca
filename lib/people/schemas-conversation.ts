import { z } from "zod";

/** arca-connect's Conversation.Summary, plus the encounter facts the app
 *  already holds (when, where, what the person said about consent). */
export const conversationBodySchema = z.object({
  conversationId: z.string().trim().min(1).max(64),
  startedAt: z.string().max(40).refine((v) => !Number.isNaN(new Date(v).getTime()), "invalid time"),
  place: z.string().trim().max(200).nullish(),
  title: z.string().trim().max(200).nullish(),
  topics: z.array(z.string().trim().max(200)).max(10).optional(),
  promises: z
    .array(
      z.object({
        who: z.enum(["me", "them"]),
        what: z.string().trim().min(1).max(300),
        when: z.string().trim().max(100).nullish(),
      }),
    )
    .max(20)
    .optional(),
  about: z
    .object({
      role: z.string().trim().max(200).nullish(),
      interests: z.array(z.string().trim().max(100)).max(10).nullish(),
      howMet: z.string().trim().max(200).nullish(),
    })
    .nullish(),
  recordingConsent: z.boolean().nullable(),
});
