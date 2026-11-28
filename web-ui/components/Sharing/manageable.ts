import type { ServerInfo } from "@s3m/shared";

const manageableServers = (servers: readonly ServerInfo[]): ServerInfo[] =>
   servers.filter((server) => server.canShare);

// the sharing page opens on the current server when it can be shared, otherwise the first that can
const defaultManageableServer = (
   manageable: readonly ServerInfo[],
   currentServerId: string | null | undefined
): ServerInfo | undefined =>
   (currentServerId &&
      manageable.find((server) => server.id === currentServerId)) ||
   manageable[0];

export { defaultManageableServer, manageableServers };
