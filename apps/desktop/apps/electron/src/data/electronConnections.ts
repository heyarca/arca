import type { ConnectionsData } from "../../../desktop/src/data/connections";
import type { DaemonClient } from "./daemon";

export function electronConnections(client: DaemonClient): ConnectionsData {
  return {
    check: app => client.json("POST", "/v3/connections/check", { toolkit: app }),
    connect: app => client.json("POST", "/v3/connections/connect", { toolkit: app }),
    disconnect: app => client.json("POST", "/v3/connections/disconnect", { toolkit: app }),
    allowMacCalendar: async () => { await client.json("POST", "/v3/chat/calendar-access"); },
  };
}
