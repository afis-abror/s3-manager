import { useAuthStore } from "@/lib/stores/auth-store";
import type { GlobalPermission } from "@s3m/shared";

/** Whether the signed-in user's role grants an instance-wide permission. */
const useGlobalPermission = (permission: GlobalPermission): boolean =>
   useAuthStore(
      (state) => state.data?.user.permissions.includes(permission) ?? false
   );

export { useGlobalPermission };
