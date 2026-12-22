/** What a daemon refusal carries; screens pick their words by `code`. */
export type ErrorBody = { code: string; message: string };

export function asErrorBody(error: unknown): ErrorBody {
  const fields = typeof error === "object" && error !== null ? error as Record<string, unknown> : {};
  return typeof fields.code === "string" && typeof fields.message === "string"
    ? { code: fields.code, message: fields.message }
    : { code: "internal", message: "" };
}
