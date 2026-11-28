import {
   listSessions,
   revokeOtherSessions,
   revokeSession,
   type DeviceSession,
} from "@/lib/auth";
import useApiMutation, {
   type MutationScope,
} from "@/lib/hooks/mutations/useApiMutation";
import { queryKeys } from "@/lib/query-keys";
import { useUserId } from "@/lib/stores/session-store";
import { useQuery } from "@tanstack/react-query";

type Session = DeviceSession;

const newestFirst = (a: Session, b: Session): number =>
   b.createdAt - a.createdAt;

const sessionsQuery = (userId: string) => ({
   queryKey: queryKeys.sessions(userId),
   queryFn: async (): Promise<Session[]> =>
      [...(await listSessions())].sort(newestFirst),
});

const useSessions = () => {
   const userId = useUserId();
   return useQuery({ ...sessionsQuery(userId), enabled: Boolean(userId) });
};

const sessionsOf = ({ scope }: { scope: MutationScope }) => [
   queryKeys.sessions(scope.userId),
];

const useRevokeSession = () =>
   useApiMutation<void, Error, { id: string }>({
      request: ({ id }) => revokeSession(id),
      success: "Signed out on that device",
      invalidates: sessionsOf,
      failure: "Couldn't sign that device out",
   });

const useRevokeOtherSessions = () =>
   useApiMutation<void, Error, void>({
      request: () => revokeOtherSessions(),
      success: "Signed out everywhere else",
      invalidates: sessionsOf,
      failure: "Couldn't sign the other devices out",
   });

export { sessionsQuery, useRevokeOtherSessions, useRevokeSession, useSessions };
export type { Session };
