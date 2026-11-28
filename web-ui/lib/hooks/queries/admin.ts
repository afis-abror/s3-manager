import { api } from "@/lib/api";
import type { DeviceSession } from "@/lib/auth";
import useApiMutation from "@/lib/hooks/mutations/useApiMutation";
import { queryKeys } from "@/lib/query-keys";
import { useUserId } from "@/lib/stores/session-store";
import type {
   GlobalPermission,
   PermissionInfo,
   RoleInfo,
   UserInfo,
} from "@s3m/shared";
import { toast } from "@s3m/ui/components/toast";
import { useQuery } from "@tanstack/react-query";

const useAdminUsers = () => {
   const userId = useUserId();
   return useQuery({
      queryKey: queryKeys.adminUsers(userId),
      queryFn: ({ signal }) => api.get<UserInfo[]>("/api/users", signal),
      enabled: Boolean(userId),
   });
};

const useAdminRoles = (enabled = true) => {
   const userId = useUserId();
   return useQuery({
      queryKey: queryKeys.adminRoles(userId),
      queryFn: ({ signal }) => api.get<RoleInfo[]>("/api/roles", signal),
      enabled: Boolean(userId) && enabled,
   });
};

const usePermissionCatalog = () =>
   useQuery({
      queryKey: queryKeys.permissions,
      queryFn: ({ signal }) =>
         api.get<PermissionInfo[]>("/api/permissions", signal),
      staleTime: Infinity,
   });

const useAllSessions = () => {
   const userId = useUserId();
   return useQuery({
      queryKey: queryKeys.adminSessions(userId),
      queryFn: ({ signal }) =>
         api.get<DeviceSession[]>("/api/sessions", signal),
      enabled: Boolean(userId),
   });
};

type UserDraft = {
   username: string;
   name: string;
   email: string;
   roleId: string;
   password: string;
};

type UserEdit = {
   id: string;
   name?: string;
   email?: string;
   roleId?: string;
   disabled?: boolean;
   password?: string;
};

const usersAndRoles = ({ scope }: { scope: { userId: string } }) => [
   queryKeys.adminUsers(scope.userId),
   queryKeys.adminRoles(scope.userId),
];

const useCreateUser = () =>
   useApiMutation<UserInfo, Error, UserDraft>({
      request: (draft) => api.post<UserInfo>("/api/users", draft),
      success: ({ data }) => toast.success(`Created ${data.username}`),
      invalidates: usersAndRoles,
   });

const useUpdateUser = () =>
   useApiMutation<UserInfo, Error, UserEdit>({
      request: ({ id, ...patch }) =>
         api.patch<UserInfo>(`/api/users/${encodeURIComponent(id)}`, patch),
      success: "User updated",
      invalidates: usersAndRoles,
   });

const useDeleteUser = () =>
   useApiMutation<void, Error, { id: string }>({
      request: ({ id }) =>
         api.delete<void>(`/api/users/${encodeURIComponent(id)}`),
      success: "User deleted",
      invalidates: usersAndRoles,
   });

type RoleDraft = {
   id?: string;
   name: string;
   description: string;
   permissions: GlobalPermission[];
};

const useSaveRole = () =>
   useApiMutation<RoleInfo, Error, RoleDraft>({
      request: ({ id, ...draft }) =>
         id
            ? api.put<RoleInfo>(`/api/roles/${encodeURIComponent(id)}`, draft)
            : api.post<RoleInfo>("/api/roles", draft),
      success: ({ variables }) =>
         toast.success(variables.id ? "Role saved" : "Role created"),
      invalidates: usersAndRoles,
   });

const useDeleteRole = () =>
   useApiMutation<void, Error, { id: string }>({
      request: ({ id }) =>
         api.delete<void>(`/api/roles/${encodeURIComponent(id)}`),
      success: "Role deleted",
      invalidates: usersAndRoles,
   });

const useRevokeAnySession = () =>
   useApiMutation<void, Error, { id: string }>({
      request: ({ id }) =>
         api.delete<void>(`/api/sessions/${encodeURIComponent(id)}`),
      success: "Session signed out",
      invalidates: ({ scope }) => [queryKeys.adminSessions(scope.userId)],
      failure: "Couldn't sign that session out",
   });

export {
   useAdminRoles,
   useAdminUsers,
   useAllSessions,
   useCreateUser,
   useDeleteRole,
   useDeleteUser,
   usePermissionCatalog,
   useRevokeAnySession,
   useSaveRole,
   useUpdateUser,
};
export type { RoleDraft, UserDraft, UserEdit };
