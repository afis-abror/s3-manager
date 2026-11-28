import { api, setUnauthorizedHandler } from "./api";
import { loginPathFor } from "./auth-redirect";
import { confirmNavigation } from "./navigation-guard";
import { clearQueryCache } from "./query-client";
import { clearToken, getToken, setToken } from "./token";
import useSessionStore from "@/lib/stores/session-store";
import {
   resetUploads,
   suspendUploads,
   uploadsInProgress,
} from "@/lib/stores/upload-store/lifecycle";
import { forgetAccountSessions } from "@/lib/utils/s3/multipart-session";
import { SITE_PATHS } from "@s3m/shared";
import Router from "next/router";
import { useEffect } from "react";
import {
   useAuthStore,
   type AccountUser,
   type MeResponse,
   type SessionData,
} from "./stores/auth-store";

const toSession = ({ user, session }: MeResponse): SessionData => ({
   user: { ...user, emailVerified: true },
   session: {
      id: session.id,
      createdAt: new Date(session.createdAt),
      expiresAt: new Date(session.expiresAt),
   },
});

let inflight: Promise<void> | null = null;

const refetchSession = (): Promise<void> => {
   if (inflight) return inflight;
   if (!getToken()) {
      useAuthStore.setState({
         data: null,
         error: null,
         isPending: false,
         isRefetching: false,
      });
      return Promise.resolve();
   }
   useAuthStore.setState((s) => ({ isRefetching: s.data !== null }));
   inflight = api
      .get<MeResponse>("/api/me")
      .then((me) => {
         const data = toSession(me);
         useSessionStore.getState().setUserId(data.user.id);
         useAuthStore.setState({
            data,
            error: null,
            isPending: false,
            isRefetching: false,
         });
      })
      .catch((error: unknown) => {
         const status =
            typeof error === "object" && error && "status" in error
               ? (error as { status: number }).status
               : 0;
         if (status === 401) {
            clearToken();
            useAuthStore.setState({
               data: null,
               error: null,
               isPending: false,
               isRefetching: false,
            });
         } else {
            useAuthStore.setState({
               error,
               isPending: false,
               isRefetching: false,
            });
         }
      })
      .finally(() => {
         inflight = null;
      });
   return inflight;
};

let started = false;

/** The signed-in user and session, loaded once per page and on demand. */
const useSession = () => {
   const state = useAuthStore();
   useEffect(() => {
      if (started) return;
      started = true;
      void refetchSession();
   }, []);
   return { ...state, refetch: refetchSession };
};

const authClient = { useSession };

type LoginResponse = { token: string; user: MeResponse["user"] };

/** Sign in with a username and password. Throws ApiError on failure. */
const signIn = async (username: string, password: string): Promise<void> => {
   const res = await api.post<LoginResponse>("/auth/login", {
      username,
      password,
   });
   setToken(res.token);
   clearQueryCache();
   await refetchSession();
};

let signingOut = false;
let signOutPromise: Promise<void> | null = null;

const isSigningOut = (): boolean => signingOut;

const SIGN_OUT_UPLOAD_CLEANUP_MS = 3000;

const settleUploadCleanup = (cleanup: Promise<void>): Promise<void> =>
   new Promise((resolve) => {
      const finish = () => {
         clearTimeout(deadline);
         resolve();
      };
      const deadline = setTimeout(finish, SIGN_OUT_UPLOAD_CLEANUP_MS);
      void cleanup.then(finish, finish);
   });

const signOut = (redirectTo: string = SITE_PATHS.login): Promise<void> => {
   if (signOutPromise) return signOutPromise;
   signingOut = true;
   const resumeUploads = suspendUploads();
   const userId = useAuthStore.getState().data?.user.id;
   signOutPromise = (async () => {
      try {
         await settleUploadCleanup(
            resetUploads().then(() =>
               userId ? forgetAccountSessions(userId) : undefined
            )
         );
         if (getToken()) {
            await api.post<void>("/auth/logout").catch(() => undefined);
         }
         clearToken();
         clearQueryCache();
         useSessionStore.getState().clearSession();
         useAuthStore.setState({
            data: null,
            error: null,
            isPending: false,
            isRefetching: false,
         });
         await Router.replace(redirectTo);
      } finally {
         signingOut = false;
         signOutPromise = null;
         resumeUploads();
      }
   })();
   return signOutPromise;
};

const UPLOADS_RUNNING_MESSAGE =
   "Uploads are still running. Signing out cancels them. Sign out anyway?";

const requestSignOut = (redirectTo?: string): Promise<void> => {
   if (signOutPromise) return signOutPromise;
   if (!confirmNavigation()) return Promise.resolve();
   if (uploadsInProgress() && !window.confirm(UPLOADS_RUNNING_MESSAGE))
      return Promise.resolve();
   return signOut(redirectTo);
};

setUnauthorizedHandler(() => {
   void resetUploads();
   if (signingOut || useAuthStore.getState().data === null) {
      clearToken();
      return;
   }
   void signOut(loginPathFor(Router.asPath, "expired")).catch(() => undefined);
});

const changePassword = (currentPassword: string, newPassword: string) =>
   api.post<void>("/api/me/password", { currentPassword, newPassword });

const updateProfileName = async (name: string): Promise<void> => {
   await api.patch("/api/me", { name });
   await refetchSession();
};

type DeviceSession = {
   id: string;
   userId: string;
   username: string;
   userAgent: string;
   createdAt: number;
   lastSeenAt: number;
   expiresAt: number;
   current: boolean;
};

const listSessions = () => api.get<DeviceSession[]>("/api/me/sessions");

const revokeSession = (id: string) =>
   api.delete<void>(`/api/me/sessions/${encodeURIComponent(id)}`);

const revokeOtherSessions = () =>
   api.post<void>("/api/me/sessions/revoke-others");

export {
   authClient,
   changePassword,
   isSigningOut,
   listSessions,
   refetchSession,
   requestSignOut,
   revokeOtherSessions,
   revokeSession,
   signIn,
   signOut,
   updateProfileName,
   useAuthStore,
   useSession,
};
export type { AccountUser, DeviceSession, SessionData };
