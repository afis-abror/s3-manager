import type { GlobalPermission } from "@s3m/shared";
import { create } from "zustand";

type AccountUser = {
   id: string;
   username: string;
   email: string;
   name: string;
   roleId: string;
   roleName: string;
   permissions: GlobalPermission[];
   disabled: boolean;
   createdAt: number;
   /** Always true: accounts are created by admins, there is no email step. */
   emailVerified: true;
};

type CurrentSession = { id: string; createdAt: Date; expiresAt: Date };

type SessionData = { user: AccountUser; session: CurrentSession };

type MeResponse = {
   user: Omit<AccountUser, "emailVerified">;
   session: { id: string; createdAt: number; expiresAt: number };
};

type AuthState = {
   data: SessionData | null;
   error: unknown;
   isPending: boolean;
   isRefetching: boolean;
};

const useAuthStore = create<AuthState>()(() => ({
   data: null,
   error: null,
   isPending: true,
   isRefetching: false,
}));

export { useAuthStore };
export type { AccountUser, CurrentSession, MeResponse, SessionData };
