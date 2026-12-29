export type AppId = "GOOGLECALENDAR" | "MACCALENDAR";
export type Choice = { id: string | null; generation: string; name?: string | null };
export type Verdict = {
  state?: "on" | "off" | "unchecked" | "pending";
  choice?: Choice | null;
  reason?: string;
  url?: string;
};
export type ConnectionsData = (action: "check" | "connect" | "disconnect", body: {
  toolkit: AppId;
  attempt?: string;
  shown?: Choice | null;
  cancel?: boolean;
  card?: string;
  relink?: boolean;
}) => Promise<Verdict>;

export function signInUrl(raw: string) {
  try {
    const url = new URL(raw);
    return url.origin === "https://connect.composio.dev" && !url.username && !url.password
      && url.pathname.startsWith("/link/") && url.pathname.length > 6;
  } catch { return false; }
}
