import QueryStatus from "@/components/query-status";
import RefreshButton from "@/components/refresh-button";
import RelativeTime from "@/components/relative-time";
import SettingsCard from "@/components/Settings/card";
import { useAllSessions, useRevokeAnySession } from "@/lib/hooks/queries/admin";
import { Badge } from "@s3m/ui/components/badge";
import { Button } from "@s3m/ui/components/button";
import { Skeleton } from "@s3m/ui/components/skeleton";

const SessionsAdmin = () => {
   const sessions = useAllSessions();
   const revoke = useRevokeAnySession();

   return (
      <SettingsCard
         flush
         title="All sessions"
         description="Every signed-in device across the instance. Signing one out takes effect on its next request."
         action={
            <RefreshButton
               size="icon-sm"
               spinning={sessions.isFetching}
               onClick={() => void sessions.refetch()}
            />
         }
      >
         <QueryStatus
            error={sessions.error}
            loading={sessions.isLoading}
            title="Couldn't load sessions"
            className="min-h-48"
            retrying={sessions.isFetching}
            onRetry={() => void sessions.refetch()}
            skeleton={
               <div aria-busy="true" className="flex flex-col gap-3 p-6">
                  <Skeleton className="h-4 w-1/2" />
               </div>
            }
         >
            <ul className="divide-y divide-viewerborder">
               {(sessions.data ?? []).length === 0 && (
                  <li className="px-6 py-6 text-sm text-viewertext">
                     No active sessions.
                  </li>
               )}
               {(sessions.data ?? []).map((s) => (
                  <li
                     key={s.id}
                     className="flex min-h-14 flex-wrap items-center gap-x-3 gap-y-1 px-6 py-3 text-sm"
                  >
                     <span className="flex min-w-0 flex-1 basis-56 flex-col">
                        <span className="flex min-w-0 items-center gap-2">
                           <span className="truncate font-medium text-viewerblack">
                              {s.username}
                           </span>
                           {s.current && <Badge>This device</Badge>}
                        </span>
                        <span
                           className="truncate text-viewertext"
                           title={s.userAgent}
                        >
                           <RelativeTime
                              date={new Date(s.lastSeenAt).toISOString()}
                              prefix="Active "
                           />
                           {s.userAgent ? ` · ${s.userAgent}` : ""}
                        </span>
                     </span>
                     <Button
                        type="button"
                        variant="ghost"
                        size="sm"
                        disabled={s.current || revoke.isPending}
                        loading={
                           revoke.isPending && revoke.variables?.id === s.id
                        }
                        onClick={() => revoke.mutate({ id: s.id })}
                     >
                        Sign out
                     </Button>
                  </li>
               ))}
            </ul>
         </QueryStatus>
      </SettingsCard>
   );
};

export default SessionsAdmin;
