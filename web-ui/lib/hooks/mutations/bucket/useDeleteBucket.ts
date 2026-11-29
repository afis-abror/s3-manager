import { api, bucketPath, type ApiError } from "@/lib/api";
import useApiMutation, {
   invalidateOn,
} from "@/lib/hooks/mutations/useApiMutation";
import { queryKeys } from "@/lib/query-keys";

type DeleteBucket = { bucketName: string; emptyFirst: boolean };

const useDeleteBucket = () =>
   useApiMutation<void, ApiError, DeleteBucket>({
      request: ({ bucketName, emptyFirst }, { serverId }) =>
         api.post<void>(`${bucketPath(serverId, bucketName)}/destroy`, {
            confirmName: bucketName,
            emptyFirst,
         }),
      removes: ({ variables, scope }) => [
         queryKeys.bucket(scope.userId, scope.serverId, variables.bucketName),
      ],
      invalidates: ({ scope }) => [
         queryKeys.buckets(scope.userId, scope.serverId),
         queryKeys.shares(scope.userId, scope.serverId),
      ],
      failure: invalidateOn(404, ({ scope }) => [
         queryKeys.buckets(scope.userId, scope.serverId),
      ]),
   });

export default useDeleteBucket;
