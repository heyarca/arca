import type { ConnectionsData } from "../../../desktop/src/data/connections";
import type { DaemonClient } from "./daemon";

export function electronConnections(client: DaemonClient): ConnectionsData {
  return (action, body) => client.json("POST", "/v3/connections/" + action, body);
}
