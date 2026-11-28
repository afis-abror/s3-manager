import { ApiError, api } from "@/lib/api";
import {
   BucketCheck,
   MAX_VALIDATE_BUCKETS,
   ValidateBucketsInput,
   chunk,
} from "@s3m/shared";
import { useMutation } from "@tanstack/react-query";

const useValidateBuckets = () =>
   useMutation<BucketCheck[], ApiError, ValidateBucketsInput>({
      mutationFn: async ({ encryptedCredentials, bucketNames }) => {
         const results: BucketCheck[] = [];
         for (const names of chunk(bucketNames, MAX_VALIDATE_BUCKETS)) {
            const page = await api.post<{ results: BucketCheck[] }>(
               "/api/servers/validate-buckets",
               { encryptedCredentials, bucketNames: names }
            );
            results.push(...page.results);
         }
         return results;
      },
   });

export default useValidateBuckets;
