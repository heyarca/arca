import { z } from "zod";

const day = z.string().regex(/^\d{4}-\d{2}-\d{2}$/, "YYYY-MM-DD");

export const TaskPatch = z.object({
  title: z.string().trim().min(1).max(300).optional(),
  due: day.nullable().optional(),
  assigneeId: z.string().uuid().nullable().optional(),
  state: z.enum(["todo", "doing", "done"]).optional(),
});

export const TaskCreate = TaskPatch.extend({
  title: z.string().trim().min(1).max(300),
  sourceRef: z.string().max(500).nullable().optional(),
  sourceQuote: z.string().max(2000).nullable().optional(),
});
