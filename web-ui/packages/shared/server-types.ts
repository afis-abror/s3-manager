import type { AuditAccess } from "./audit-types";

// const objects rather than enums so the API's strings are assignable without a conversion
const Role = {
   OWNER: "OWNER",
   MANAGER: "MANAGER",
   EDITOR: "EDITOR",
   VIEWER: "VIEWER",
} as const;
type Role = (typeof Role)[keyof typeof Role];

const Provider = {
   S3: "S3",
   R2: "R2",
   Other: "Other",
} as const;
type Provider = (typeof Provider)[keyof typeof Provider];

type GrantableRole = Exclude<Role, typeof Role.OWNER>;

/** Instance-wide permissions a user's role grants. */
const GLOBAL_PERMISSIONS = [
   "server.create",
   "server.share",
   "server.manage_all",
   "user.manage",
   "role.manage",
   "audit.view_all",
   "session.manage_all",
] as const;
type GlobalPermission = (typeof GLOBAL_PERMISSIONS)[number];

type ServerInfo = {
   id: string;
   name: string;
   userRole: Role;
   provider: Provider;
   capabilities: StorageCapabilities;
   canCreateBucket: boolean;
   /** Take buckets off a restricted server's list; storage is untouched. */
   canRemoveBuckets: boolean;
   /** Delete buckets from storage (owners). */
   canDeleteBuckets: boolean;
   /** The caller may add, change or remove shares. */
   canShare: boolean;
   /** The caller reached it through a share rather than owning it. */
   shared: boolean;
   ownerName: string;
   audit: AuditAccess;
};

type ServerPage = { servers: ServerInfo[]; nextCursor: string | null };

type StorageCapabilities = {
   writable: boolean;
   deleteProtection: "conditional" | "checked" | null;
   notice: string | null;
};

type BucketAccessEntry = {
   bucketName: string;
   role: Role;
   folders: string[] | null;
};

type ShareSubject = { type: "user" | "role"; id: string };

type Share = {
   id: string;
   serverId: string;
   subject: ShareSubject;
   subjectName: string;
   role: GrantableRole;
   allBuckets: boolean;
   grants: BucketAccessEntry[];
   createdBy: string;
   createdAt: number;
   canEdit: boolean;
};

type ShareList = { shares: Share[]; canShare: boolean; ownerName: string };

type ShareInput = {
   role: GrantableRole;
   allBuckets: boolean;
   grants: {
      bucketName: string;
      role: GrantableRole;
      folders: string[] | null;
   }[];
};

type SubjectHit = { subject: ShareSubject; name: string; detail: string };

type UserInfo = {
   id: string;
   username: string;
   email: string;
   name: string;
   roleId: string;
   roleName: string;
   permissions: GlobalPermission[];
   disabled: boolean;
   createdAt: number;
};

type RoleInfo = {
   id: string;
   name: string;
   description: string;
   builtin: boolean;
   permissions: GlobalPermission[];
   userCount: number;
};

type PermissionInfo = { id: GlobalPermission; description: string };

type ApiError = {
   message: string;
   code?: string;
};

type EstablishResult = {
   listBucketsAllowed: boolean;
   bucketCount: number;
   provider: Provider;
};

type BucketCheck = { bucketName: string; accessible: boolean };

type PublicConfig = {
   allowInsecureEndpoints: boolean;
   encryptionPublicKey: string;
   version: string;
};

export { GLOBAL_PERMISSIONS, Provider, Role };
export type {
   ApiError,
   BucketAccessEntry,
   BucketCheck,
   EstablishResult,
   GlobalPermission,
   GrantableRole,
   PermissionInfo,
   PublicConfig,
   RoleInfo,
   ServerInfo,
   ServerPage,
   Share,
   ShareInput,
   ShareList,
   ShareSubject,
   StorageCapabilities,
   SubjectHit,
   UserInfo,
};
