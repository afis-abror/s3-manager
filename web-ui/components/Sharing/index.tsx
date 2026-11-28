import { BackToDashboard } from "@/components/Layout/error-state";
import { ConfirmDialog } from "@/components/Modals/confirm-dialog";
import QueryStatus from "@/components/query-status";
import SettingsCard from "@/components/Settings/card";
import StatusMessage from "@/components/status-message";
import useBucketsForServer from "@/lib/hooks/queries/s3/useBucketsForServer";
import useServers from "@/lib/hooks/queries/server/useServers";
import {
   useDeleteShare,
   useShares,
} from "@/lib/hooks/queries/server/useShares";
import { sharingPath } from "@/lib/server-paths";
import { useUserId } from "@/lib/stores/session-store";
import { ROLE_LABELS } from "@s3m/permissions";
import type { ServerInfo, Share } from "@s3m/shared";
import { Badge } from "@s3m/ui/components/badge";
import { Button } from "@s3m/ui/components/button";
import { Skeleton } from "@s3m/ui/components/skeleton";
import { Share2, ShieldOff } from "lucide-react";
import { useRouter } from "next/router";
import { useEffect, useMemo, useState } from "react";
import { defaultManageableServer, manageableServers } from "./manageable";
import ShareDialog, { SubjectIcon } from "./share-dialog";
import ServerPicker from "./server-picker";

const find = (servers: readonly ServerInfo[], id: string | null) =>
   id ? servers.find((server) => server.id === id) : undefined;

const reach = (share: Share): string => {
   if (share.allBuckets) return "Every bucket";
   if (share.grants.length === 0) return "No buckets yet";
   return share.grants
      .map((g) =>
         g.folders
            ? `${g.bucketName} (${g.folders.length === 1 ? g.folders[0] : `${g.folders.length} folders`})`
            : g.bucketName
      )
      .join(", ");
};

type Editing = { share: Share | null } | null;

const ShareRows = ({
   server,
   onEdit,
}: {
   server: ServerInfo;
   onEdit: (share: Share) => void;
}) => {
   const { data, error, isLoading, isFetching, refetch } = useShares(server.id);
   const remove = useDeleteShare();
   const [removing, setRemoving] = useState<Share | null>(null);

   return (
      <>
         <QueryStatus
            error={error}
            loading={isLoading}
            title="Couldn't load who this server is shared with"
            className="min-h-48"
            retrying={isFetching}
            onRetry={() => void refetch()}
            skeleton={
               <div aria-busy="true" className="flex flex-col gap-3 p-6">
                  <Skeleton className="h-4 w-1/2" />
                  <Skeleton className="h-4 w-2/3" />
               </div>
            }
         >
            <ul className="divide-y divide-viewerborder">
               <li className="flex min-h-14 items-center gap-3 px-6 py-3 text-sm">
                  <span className="min-w-0 flex-1">
                     <span className="font-medium text-viewerblack">
                        {data?.ownerName || "Owner"}
                     </span>
                     <span className="text-viewertext"> · connected it</span>
                  </span>
                  <Badge>{ROLE_LABELS.OWNER}</Badge>
               </li>
               {(data?.shares ?? []).length === 0 && (
                  <li className="px-6 py-6 text-sm text-viewertext">
                     Not shared with anyone yet.
                  </li>
               )}
               {(data?.shares ?? []).map((share) => (
                  <li
                     key={share.id}
                     className="flex min-h-14 flex-wrap items-center gap-x-3 gap-y-1 px-6 py-3 text-sm"
                  >
                     <span className="flex min-w-0 flex-1 basis-60 flex-col">
                        <span className="flex min-w-0 items-center gap-2">
                           <SubjectIcon subject={share.subject} />
                           <span className="truncate font-medium text-viewerblack">
                              {share.subjectName || "(deleted)"}
                           </span>
                           {share.subject.type === "role" && (
                              <span className="text-viewertext">role</span>
                           )}
                        </span>
                        <span
                           className="truncate text-viewertext"
                           title={reach(share)}
                        >
                           {reach(share)}
                        </span>
                     </span>
                     <Badge>{ROLE_LABELS[share.role]}</Badge>
                     <span className="flex shrink-0 gap-1">
                        <Button
                           type="button"
                           variant="ghost"
                           size="sm"
                           disabled={!share.canEdit}
                           onClick={() => onEdit(share)}
                        >
                           Edit
                        </Button>
                        <Button
                           type="button"
                           variant="ghost"
                           size="sm"
                           disabled={!share.canEdit || remove.isPending}
                           onClick={() => setRemoving(share)}
                        >
                           Remove
                        </Button>
                     </span>
                  </li>
               ))}
            </ul>
         </QueryStatus>
         {removing && (
            <ConfirmDialog
               title={`Remove access for ${removing.subjectName}?`}
               description={
                  removing.subject.type === "role"
                     ? "Everyone who reaches this server only through this role loses access."
                     : "They lose access unless their role still has it."
               }
               confirmLabel="Remove access"
               isPending={remove.isPending}
               onClose={() => setRemoving(null)}
               onConfirm={() =>
                  remove.mutate(
                     { serverId: server.id, shareId: removing.id },
                     { onSuccess: () => setRemoving(null) }
                  )
               }
            />
         )}
      </>
   );
};

const SharingSettings = () => {
   const router = useRouter();
   const userId = useUserId();
   const {
      servers,
      currentServer,
      isSessionPending,
      isServerListLoading,
      serverListError,
      isFetching,
      refetch,
   } = useServers();
   const manageable = useMemo(() => manageableServers(servers), [servers]);
   const requested =
      typeof router.query.server === "string" ? router.query.server : null;
   const loading = !router.isReady || isSessionPending || isServerListLoading;
   const selected = loading
      ? null
      : (find(manageable, requested) ??
        defaultManageableServer(manageable, currentServer?.id) ??
        null);
   const selectedId = selected?.id ?? "";
   const [editing, setEditing] = useState<Editing>(null);

   useEffect(() => {
      if (!selectedId || selectedId === requested) return;
      void router.replace(sharingPath(selectedId), undefined, {
         shallow: true,
      });
   }, [requested, router, selectedId]);

   const { buckets, isLoading: isBucketsLoading } = useBucketsForServer(
      userId,
      selectedId
   );

   if (!loading && manageable.length === 0) {
      return (
         <SettingsCard
            flush
            title="Sharing"
            description="Choose who can open your servers."
         >
            {serverListError ? (
               <QueryStatus
                  error={serverListError}
                  title="Couldn't load your servers"
                  className="min-h-72"
                  retrying={isFetching}
                  onRetry={() => void refetch()}
               />
            ) : (
               <StatusMessage
                  icon={ShieldOff}
                  title="No servers to share"
                  className="min-h-72"
                  actions={<BackToDashboard />}
               >
                  You can share servers you own. Managers of a shared server can
                  share it too when their role has the server.share permission.
               </StatusMessage>
            )}
         </SettingsCard>
      );
   }

   return (
      <div className="flex min-w-0 flex-col gap-4">
         <div className="flex min-h-9 min-w-0 flex-wrap items-center justify-between gap-3">
            <ServerPicker
               servers={manageable}
               selected={selected}
               loading={loading}
               onChange={(serverId) =>
                  void router.replace(sharingPath(serverId), undefined, {
                     shallow: true,
                  })
               }
            />
            <Button
               disabled={!selected}
               onClick={() => setEditing({ share: null })}
            >
               <Share2 aria-hidden="true" />
               Share
            </Button>
         </div>
         <SettingsCard
            flush
            title="People and roles"
            description="Each share gives one user, or everyone holding a role, an access level and a set of buckets. The highest of a user's shares wins."
         >
            {selected ? (
               <ShareRows
                  server={selected}
                  onEdit={(share) => setEditing({ share })}
               />
            ) : (
               <div className="flex flex-col gap-3 p-6">
                  <Skeleton className="h-4 w-1/2" />
               </div>
            )}
         </SettingsCard>
         {editing && selected && (
            <ShareDialog
               server={selected}
               buckets={buckets}
               isBucketsLoading={isBucketsLoading}
               share={editing.share}
               onClose={() => setEditing(null)}
            />
         )}
      </div>
   );
};

export default SharingSettings;
