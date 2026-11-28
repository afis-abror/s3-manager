const withServer = (path: string, serverId: string) =>
   `${path}?server=${encodeURIComponent(serverId)}`;

const auditPath = (serverId: string) => withServer("/audit", serverId);

const sharingPath = (serverId: string) =>
   withServer("/settings/sharing", serverId);

export { auditPath, sharingPath };
