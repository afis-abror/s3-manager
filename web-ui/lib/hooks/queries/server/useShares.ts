import { api, qs, serverPath, sharePath } from "@/lib/api";
import useApiMutation from "@/lib/hooks/mutations/useApiMutation";
import { queryKeys } from "@/lib/query-keys";
import { useUserId } from "@/lib/stores/session-store";
import type {
   Share,
   ShareInput,
   ShareList,
   ShareSubject,
   SubjectHit,
} from "@s3m/shared";
import { toast } from "@s3m/ui/components/toast";
import { keepPreviousData, useQuery } from "@tanstack/react-query";

const useShares = (serverId: string) => {
   const userId = useUserId();
   return useQuery({
      queryKey: queryKeys.shares(userId, serverId),
      queryFn: ({ signal }) =>
         api.get<ShareList>(`${serverPath(serverId)}/shares`, signal),
      enabled: Boolean(userId && serverId),
   });
};

const useShareSubjects = (q: string, enabled: boolean) => {
   const userId = useUserId();
   return useQuery({
      queryKey: queryKeys.shareSubjects(userId, q),
      queryFn: ({ signal }) =>
         api.get<SubjectHit[]>(`/api/share-subjects${qs({ q })}`, signal),
      enabled: Boolean(userId) && enabled,
      placeholderData: keepPreviousData,
   });
};

type SaveShare = {
   serverId: string;
   shareId?: string;
   subject: ShareSubject;
   share: ShareInput;
};

const useSaveShare = () =>
   useApiMutation<Share, Error, SaveShare>({
      request: ({ serverId, shareId, subject, share }) =>
         shareId
            ? api.patch<Share>(sharePath(serverId, shareId), share)
            : api.post<Share>(`${serverPath(serverId)}/shares`, {
                 subject,
                 ...share,
              }),
      success: ({ variables }) =>
         toast.success(variables.shareId ? "Access updated" : "Server shared"),
      invalidates: ({ scope, variables }) => [
         queryKeys.shares(scope.userId, variables.serverId),
      ],
   });

const useDeleteShare = () =>
   useApiMutation<void, Error, { serverId: string; shareId: string }>({
      request: ({ serverId, shareId }) =>
         api.delete<void>(sharePath(serverId, shareId)),
      success: "Access removed",
      invalidates: ({ scope, variables }) => [
         queryKeys.shares(scope.userId, variables.serverId),
      ],
      failure: "Couldn't remove that access",
   });

export { useDeleteShare, useSaveShare, useShareSubjects, useShares };
