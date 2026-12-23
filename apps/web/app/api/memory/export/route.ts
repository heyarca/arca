import { z } from "zod";
import { audit, route } from "@/lib/memory/http";
import { exportLegacy } from "@/lib/memory/legacy";
import { readAnswers, readRecords } from "@/lib/memory/records";

export const maxDuration = 300;

function markdown(data: Record<string, object[]>) {
  function fields(row: object, indent = ""): string {
    return Object.entries(row).map(([name, value]) => {
      const label = indent + "- **" + name + "** ";
      if (value instanceof Date) return label + value.toISOString();
      if (value && typeof value === "object" && Object.keys(value).length) {
        return label + "\n" + fields(value, indent + "  ");
      }
      const text = typeof value === "string" ? value : JSON.stringify(value);
      return label + text.replaceAll("&", "&amp;").replaceAll("<", "&lt;").replaceAll("\n", "\n" + indent + "  ");
    }).join("\n");
  }
  const lines = ["# Arca memory"];
  for (const [name, rows] of Object.entries(data)) {
    lines.push("## " + name.replaceAll("_", " ") + " (" + rows.length + ")");
    for (const row of rows) lines.push(fields(row));
  }
  return lines.join("\n\n") + "\n";
}

export const GET = route(z.strictObject({ format: z.enum(["json", "md"]).default("json") }), async (ctx, { format }) => {
  const data = {
    records: ctx.key ? (await readRecords(ctx)).records : [],
    answers: ctx.key ? await readAnswers(ctx) : [],
    ...await exportLegacy(ctx.tx, ctx.owner),
  };
  await audit(ctx, "export", Object.values(data).reduce((total, rows) => total + rows.length, 0));
  return new Response(format === "md" ? markdown(data) : JSON.stringify(data), {
    headers: {
      "content-type": format === "md" ? "text/markdown; charset=utf-8" : "application/json",
      "content-disposition": `attachment; filename="arca-memory.${format}"`,
    },
  });
});
