import FoldersOnlyLabel from "@/components/folders-only-label";
import DeleteBucketDialog from "@/components/Buckets/delete-bucket-dialog";
import RemoveBucketDialog from "@/components/Buckets/remove-bucket-dialog";
import OverflowMenu from "@/components/overflow-menu";
import {
   HIDDEN_HEADER_TEXT,
   RIGHT_ALIGNED,
} from "@/components/DataGrid/context";
import { formatDate } from "@/lib/utils/format";
import useServerInfo from "@/lib/hooks/queries/server/useServerInfo";
import { canRemoveBucket } from "@/lib/hooks/usePermission";
import { useServerId } from "@/lib/stores/session-scope";
import { bucketEntryHref } from "@/lib/utils/s3/paths";
import { ROLE_LABELS } from "@s3m/permissions";
import type { S3Bucket } from "@s3m/shared";
import { Badge } from "@s3m/ui/components/badge";
import { DropdownMenuItem } from "@s3m/ui/components/dropdown-menu";
import { SimpleTooltip } from "@s3m/ui/components/tooltip";
import type {
   ColDef,
   GetRowIdParams,
   ICellRendererParams,
} from "ag-grid-community";
import type { FitContext } from "@/components/DataGrid/fit-columns";
import { Folder, FolderMinus, Trash2 } from "lucide-react";
import Link from "next/link";
import { useState } from "react";

const BucketNameCell = (params: ICellRendererParams<S3Bucket, string>) => {
   const serverId = useServerId();
   const data = params.data;
   if (!data) return null;
   const link = (
      <Link
         href={bucketEntryHref(serverId, data)}
         className="flex h-full min-w-0 items-center gap-2.5 text-viewerblack transition-colors hover:text-viewerblue focus-visible:text-viewerblue"
      >
         <Folder
            className="size-4 shrink-0 text-viewertext"
            aria-hidden="true"
         />
         <span className="truncate" title={data.name}>
            {data.name}
         </span>
      </Link>
   );
   if (data.folders === null) return link;
   return (
      <div className="flex h-full min-w-0 items-center gap-2">
         {link}
         <SimpleTooltip label={<FoldersOnlyLabel folders={data.folders} />}>
            <Badge tabIndex={0}>Folders only</Badge>
         </SimpleTooltip>
      </div>
   );
};

type BucketActionsProps = {
   bucketName: string;
   canRemove: boolean;
   canDelete: boolean;
};

const BucketActionsMenu = ({
   bucketName,
   canRemove,
   canDelete,
}: BucketActionsProps) => {
   const [confirming, setConfirming] = useState<"remove" | "delete" | null>(
      null
   );

   return (
      <div className="flex h-full items-center justify-center">
         <OverflowMenu label={bucketName}>
            {canRemove && (
               <DropdownMenuItem onSelect={() => setConfirming("remove")}>
                  <FolderMinus aria-hidden="true" />
                  Remove from server
               </DropdownMenuItem>
            )}
            {canDelete && (
               <DropdownMenuItem
                  variant="destructive"
                  onSelect={() => setConfirming("delete")}
               >
                  <Trash2 aria-hidden="true" />
                  Delete bucket
               </DropdownMenuItem>
            )}
         </OverflowMenu>
         {canRemove && (
            <RemoveBucketDialog
               bucketName={bucketName}
               open={confirming === "remove"}
               onOpenChange={(open) => setConfirming(open ? "remove" : null)}
            />
         )}
         {canDelete && (
            <DeleteBucketDialog
               bucketName={bucketName}
               open={confirming === "delete"}
               onOpenChange={(open) => setConfirming(open ? "delete" : null)}
            />
         )}
      </div>
   );
};

const BucketRowActions = (params: ICellRendererParams<S3Bucket>) => {
   const { data: server } = useServerInfo(useServerId());
   const data = params.data;
   if (!data) return null;
   const canRemove = canRemoveBucket(server, data);
   const canDelete = Boolean(server?.canDeleteBuckets);
   return canRemove || canDelete ? (
      <BucketActionsMenu
         bucketName={data.name}
         canRemove={canRemove}
         canDelete={canDelete}
      />
   ) : null;
};

const bucketColumns: ColDef<S3Bucket>[] = [
   {
      colId: "name",
      headerName: "Name",
      flex: 3,
      minWidth: 200,
      valueGetter: (params) => params.data?.name,
      cellRenderer: BucketNameCell,
      getQuickFilterText: (params) => params.data.name,
   },
   {
      colId: "created",
      headerName: "Created",
      width: 200,
      context: { dropOrder: 1 } satisfies FitContext,
      valueGetter: (params) => params.data?.creationDate,
      valueFormatter: (params) => formatDate(params.data?.creationDate),
      getQuickFilterText: () => "",
      ...RIGHT_ALIGNED,
   },
   {
      colId: "role",
      headerName: "Your role",
      width: 120,
      context: { dropOrder: 2 } satisfies FitContext,
      valueGetter: (params) => params.data?.userRole,
      valueFormatter: (params) =>
         params.data ? ROLE_LABELS[params.data.userRole] : "",
      getQuickFilterText: () => "",
   },
   {
      colId: "actions",
      headerName: "Actions",
      headerClass: HIDDEN_HEADER_TEXT,
      width: 64,
      cellRenderer: BucketRowActions,
      cellStyle: { padding: 0 },
      getQuickFilterText: () => "",
   },
];

const bucketRowId = (params: GetRowIdParams<S3Bucket>) => params.data.name;

export { bucketColumns, bucketRowId };
