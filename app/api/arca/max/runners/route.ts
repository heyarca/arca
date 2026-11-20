import { maxUserFromRequest } from "@/lib/max/auth";
import { createMaxRoutes } from "@/lib/max/routes";
import { maxStore } from "@/lib/max/store";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

const routes = createMaxRoutes({ owner: maxUserFromRequest, store: maxStore });
export const GET = routes.getRunners;
export const POST = routes.heartbeat;
