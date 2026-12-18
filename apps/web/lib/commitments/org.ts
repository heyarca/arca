/**
 * ARCA for Teams organization membership. One user belongs to one org
 * (users.organization_id); joining an org moves the user and their devices.
 * Memory stays personal (owner = user:<id>), so moving loses nothing.
 */

import { randomInt } from "node:crypto";
import { and, count, eq } from "drizzle-orm";

import { db } from "@/lib/db/client";
import { devices, organizations, users } from "@/lib/db/schema";
import { ensureCommitmentSchema } from "./schema-bootstrap";

export type OrgInfo = {
  id: string;
  name: string;
  plan: string;
  adminUserId: string | null;
  joinCode: string | null;
  memberCount: number;
};

export class OrgError extends Error {
  constructor(message: string, readonly status: number) {
    super(message);
  }
}

async function ready() {
  const database = db();
  if (!database) throw new Error("DATABASE_URL is not set.");
  await ensureCommitmentSchema();
  return database;
}

/** Set by the /teams/join/<code> page so a later sign-in in this browser joins. */
export const JOIN_COOKIE = "arca_join";

/** No 0/O/1/I: codes get read aloud and typed. */
const ALPHABET = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
export const normalizeCode = (code: string) => code.trim().toUpperCase().replace(/[^A-Z0-9]/g, "");
export const isCode = (code: string) => /^[A-Z0-9]{6,16}$/.test(code);

export async function orgInfo(organizationId: string): Promise<OrgInfo | null> {
  const database = await ready();
  const [org] = await database.select().from(organizations).where(eq(organizations.id, organizationId)).limit(1);
  if (!org) return null;
  const [{ n }] = await database.select({ n: count() }).from(users).where(eq(users.organizationId, organizationId));
  return { id: org.id, name: org.name, plan: org.plan, adminUserId: org.adminUserId, joinCode: org.joinCode, memberCount: n };
}

/** The named admin, or — on an org nobody administers yet — its only member. */
export function isAdminOf(org: OrgInfo, userId: string): boolean {
  return org.adminUserId ? org.adminUserId === userId : org.memberCount <= 1;
}

/** The user's current organization, read from the database (a web session's
 *  claims can be older than a join or a removal). */
export async function currentOrgId(userId: string): Promise<string | null> {
  const database = await ready();
  const [row] = await database.select({ org: users.organizationId }).from(users).where(eq(users.id, userId)).limit(1);
  return row?.org ?? null;
}

async function moveUser(userId: string, organizationId: string) {
  const database = await ready();
  await database.update(users).set({ organizationId }).where(eq(users.id, userId));
  await database.update(devices).set({ organizationId }).where(eq(devices.userId, userId));
}

/** Creates (or returns) the org's invite code. Admin only; claims admin on a solo org. */
export async function inviteCode(userId: string, organizationId: string, rotate = false): Promise<string> {
  const org = await orgInfo(organizationId);
  if (!org || !isAdminOf(org, userId)) throw new OrgError("관리자만 초대할 수 있어요.", 403);
  if (org.joinCode && !rotate) return org.joinCode;
  const database = await ready();
  for (let attempt = 0; attempt < 5; attempt++) {
    const code = Array.from({ length: 8 }, () => ALPHABET[randomInt(ALPHABET.length)]).join("");
    try {
      await database
        .update(organizations)
        .set({ joinCode: code, adminUserId: org.adminUserId ?? userId })
        .where(eq(organizations.id, organizationId));
      return code;
    } catch {
      /* unique collision: try another */
    }
  }
  throw new OrgError("초대 코드를 만들지 못했어요. 다시 시도해 주세요.", 500);
}

export async function orgByCode(rawCode: string): Promise<OrgInfo | null> {
  const code = normalizeCode(rawCode);
  if (!isCode(code)) return null;
  const database = await ready();
  const [org] = await database.select({ id: organizations.id }).from(organizations).where(eq(organizations.joinCode, code)).limit(1);
  return org ? orgInfo(org.id) : null;
}

/** Moves the user into the org the code names. Refused for the admin of an
 *  org that still has other members (that would strand them). */
export async function joinByCode(userId: string, rawCode: string): Promise<OrgInfo> {
  const target = await orgByCode(rawCode);
  if (!target) throw new OrgError("초대 코드가 맞지 않아요.", 404);
  const fromId = await currentOrgId(userId);
  if (fromId === target.id) return target;
  const from = fromId ? await orgInfo(fromId) : null;
  if (from && from.memberCount > 1 && from.adminUserId === userId) {
    throw new OrgError("다른 멤버가 있는 조직의 관리자는 다른 조직으로 옮길 수 없어요.", 409);
  }
  await moveUser(userId, target.id);
  return (await orgInfo(target.id))!;
}

/** Admin removes a member: the member gets a fresh solo org of their own. */
export async function removeMember(adminId: string, organizationId: string, memberId: string): Promise<void> {
  const org = await orgInfo(organizationId);
  if (!org || !isAdminOf(org, adminId)) throw new OrgError("관리자만 내보낼 수 있어요.", 403);
  if (memberId === adminId) throw new OrgError("자기 자신은 내보낼 수 없어요.", 400);
  const database = await ready();
  const [member] = await database
    .select({ email: users.email })
    .from(users)
    .where(and(eq(users.id, memberId), eq(users.organizationId, organizationId)))
    .limit(1);
  if (!member) throw new OrgError("이 조직의 멤버가 아니에요.", 404);
  const [solo] = await database.insert(organizations).values({ name: member.email }).returning({ id: organizations.id });
  await moveUser(memberId, solo.id);
}
