import { ConfirmDialog } from "@/components/Modals/confirm-dialog";
import StaleSignIn, { isSessionStale } from "@/components/stale-sign-in";
import { isAborted } from "@/lib/api";
import useDeleteBucket from "@/lib/hooks/mutations/bucket/useDeleteBucket";
import { Checkbox } from "@s3m/ui/components/checkbox";
import { Input } from "@s3m/ui/components/input";
import { Label } from "@s3m/ui/components/label";
import { toast } from "@s3m/ui/components/toast";
import { useId, useState } from "react";

type DeleteBucketDialogProps = {
   bucketName: string;
   open: boolean;
   onOpenChange: (open: boolean) => void;
   onDeleted?: () => void;
};

const DeleteBucketDialog = ({
   bucketName,
   open,
   onOpenChange,
   onDeleted,
}: DeleteBucketDialogProps) => {
   const id = useId();
   const deleteBucket = useDeleteBucket();
   const [typed, setTyped] = useState("");
   const [emptyFirst, setEmptyFirst] = useState(false);
   const [error, setError] = useState<Error | null>(null);
   const matches = typed === bucketName;

   const close = () => {
      setTyped("");
      setEmptyFirst(false);
      setError(null);
      onOpenChange(false);
   };

   const confirm = () => {
      if (!matches || deleteBucket.isPending) return;
      setError(null);
      deleteBucket.mutate(
         { bucketName, emptyFirst },
         {
            onSuccess: () => {
               toast.success(`${bucketName} deleted.`);
               close();
               onDeleted?.();
            },
            onError: (failure) => {
               if (isAborted(failure)) return;
               setError(failure);
            },
         }
      );
   };

   const stale = isSessionStale(error);

   return (
      <ConfirmDialog
         open={open}
         form
         closable={!deleteBucket.isPending}
         onClose={close}
         title="Delete bucket"
         description={
            <>
               This deletes{" "}
               <span className="font-medium text-viewerblack">
                  {bucketName}
               </span>{" "}
               from storage and removes it for everyone this server is shared
               with. It can&apos;t be undone.
            </>
         }
         error={stale ? null : error?.message}
         confirmDisabled={!matches}
         confirmLabel={emptyFirst ? "Delete bucket and files" : "Delete bucket"}
         isPending={deleteBucket.isPending}
         onConfirm={confirm}
      >
         <div className="flex flex-col gap-4 pt-1">
            <label className="flex items-start gap-3 text-sm">
               <Checkbox
                  checked={emptyFirst}
                  disabled={deleteBucket.isPending}
                  onCheckedChange={(checked) => setEmptyFirst(checked === true)}
                  className="mt-0.5"
               />
               <span className="flex flex-col gap-0.5">
                  <span className="font-medium text-viewerblack">
                     Also delete every file in it
                  </span>
                  <span className="text-viewertext">
                     Storage refuses to delete a bucket that still has files,
                     older versions or unfinished uploads.
                  </span>
               </span>
            </label>
            <div className="flex flex-col gap-1.5">
               <Label htmlFor={id}>
                  Type <span className="font-mono">{bucketName}</span> to
                  confirm
               </Label>
               <Input
                  id={id}
                  value={typed}
                  autoComplete="off"
                  spellCheck={false}
                  disabled={deleteBucket.isPending}
                  onChange={(event) => setTyped(event.target.value)}
               />
            </div>
            {stale && (
               <StaleSignIn
                  title="Sign in again to delete a bucket"
                  action="deleting a bucket"
               />
            )}
         </div>
      </ConfirmDialog>
   );
};

export default DeleteBucketDialog;
