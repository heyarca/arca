export const MAX_KINDS = ["user_msg","agent_msg","ack","route","worker_started","worker_step","worker_done","artifact","error"] as const;
export type MaxKind = (typeof MAX_KINDS)[number];
export type MaxEventInput = { kind: MaxKind; actor: string; projectId?: string | null; payload: Record<string, unknown>; refs?: string[]; clientId?: string };
export type MaxEventRow = Omit<MaxEventInput, "projectId" | "refs" | "clientId"> & { id: number; projectId: string | null; refs: string[]; clientId: string | null; createdAt: string };
