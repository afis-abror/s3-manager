import { sessionsQuery } from "@/lib/hooks/queries/user/useSessions";
import { useUserId } from "@/lib/stores/session-store";
import { SITE_PATHS } from "@s3m/shared";
import { useQueryClient } from "@tanstack/react-query";
import { useCallback } from "react";

// a settings link warms its page's queries on hover or focus, so the page lands on rows instead of a skeleton
const usePrefetchSettings = () => {
   const queryClient = useQueryClient();
   const userId = useUserId();

   return useCallback(
      (href: string) => {
         if (!userId) return;
         if (href === SITE_PATHS.settingsProfile)
            void queryClient.prefetchQuery(sessionsQuery(userId));
      },
      [queryClient, userId]
   );
};

export default usePrefetchSettings;
