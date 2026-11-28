import Field from "@/components/form-field";
import BucketAccessPicker from "@/components/Invites/bucket-access-picker";
import {
   TOO_MANY_BUCKETS,
   accessErrors,
   accessSummaryError,
   commitDrafts,
   grantPayload,
   tooManyBuckets,
   type GrantRow,
} from "@/components/Invites/bucket-grants";
import RoleSelect from "@/components/Invites/role-select";
import { FormDialog } from "@/components/Modals/form-dialog";
import { errorMessage } from "@/lib/api";
import {
   useSaveShare,
   useShareSubjects,
} from "@/lib/hooks/queries/server/useShares";
import { useDebouncedValue } from "@/lib/hooks/useDebouncedValue";
import { ROLE_LABELS, assignableRoles, rankOf } from "@s3m/permissions";
import type {
   GrantableRole,
   S3Bucket,
   ServerInfo,
   Share,
   ShareSubject,
   SubjectHit,
} from "@s3m/shared";
import { Checkbox } from "@s3m/ui/components/checkbox";
import { Input } from "@s3m/ui/components/input";
import { cn } from "@s3m/ui/lib/utils";
import { Shield, UserRound } from "lucide-react";
import { useId, useState, type FormEvent } from "react";

type ShareDialogProps = {
   server: ServerInfo;
   buckets: S3Bucket[];
   isBucketsLoading: boolean;
   share: Share | null;
   onClose: () => void;
};

const SubjectIcon = ({ subject }: { subject: ShareSubject }) =>
   subject.type === "role" ? (
      <Shield aria-hidden="true" className="size-4 shrink-0 text-viewertext" />
   ) : (
      <UserRound
         aria-hidden="true"
         className="size-4 shrink-0 text-viewertext"
      />
   );

type SubjectPickerProps = {
   value: SubjectHit | null;
   onChange: (hit: SubjectHit | null) => void;
   disabled?: boolean;
};

const SubjectPicker = ({ value, onChange, disabled }: SubjectPickerProps) => {
   const id = useId();
   const [text, setText] = useState("");
   const q = useDebouncedValue(text.trim(), 200);
   const { data: hits, isFetching } = useShareSubjects(q, value === null);

   if (value)
      return (
         <div className="flex h-9 items-center justify-between gap-3 rounded-lg border border-viewerborder px-3 text-sm pointer-coarse:h-11">
            <span className="flex min-w-0 items-center gap-2">
               <SubjectIcon subject={value.subject} />
               <span className="truncate font-medium text-viewerblack">
                  {value.name}
               </span>
               <span className="truncate text-viewertext">
                  {value.subject.type === "role" ? "role" : value.detail}
               </span>
            </span>
            <button
               type="button"
               disabled={disabled}
               className="shrink-0 text-sm font-medium text-viewerblue hover:underline"
               onClick={() => onChange(null)}
            >
               Change
            </button>
         </div>
      );

   return (
      <div className="flex flex-col gap-2">
         <Input
            id={id}
            placeholder="Search users and roles"
            value={text}
            autoComplete="off"
            disabled={disabled}
            onChange={(event) => setText(event.target.value)}
         />
         <ul
            aria-label="Matching users and roles"
            aria-busy={isFetching}
            className="max-h-48 divide-y divide-viewerborder overflow-y-auto rounded-lg border border-viewerborder"
         >
            {(hits ?? []).length === 0 ? (
               <li className="px-3 py-2.5 text-sm text-viewertext">
                  {isFetching ? "Searching…" : "No users or roles match."}
               </li>
            ) : (
               (hits ?? []).map((hit) => (
                  <li key={`${hit.subject.type}:${hit.subject.id}`}>
                     <button
                        type="button"
                        className="flex w-full items-center gap-2 px-3 py-2 text-left text-sm outline-none hover:bg-viewergray focus-visible:bg-viewergray"
                        onClick={() => onChange(hit)}
                     >
                        <SubjectIcon subject={hit.subject} />
                        <span className="truncate font-medium text-viewerblack">
                           {hit.name}
                        </span>
                        <span className="truncate text-viewertext">
                           {hit.subject.type === "role"
                              ? "role · everyone who holds it"
                              : hit.detail}
                        </span>
                     </button>
                  </li>
               ))
            )}
         </ul>
      </div>
   );
};

const ShareDialog = ({
   server,
   buckets,
   isBucketsLoading,
   share,
   onClose,
}: ShareDialogProps) => {
   const myRole = server.userRole;
   const roles = assignableRoles(myRole);
   const [subject, setSubject] = useState<SubjectHit | null>(
      share
         ? { subject: share.subject, name: share.subjectName, detail: "" }
         : null
   );
   const [role, setRole] = useState<GrantableRole>(
      share?.role ?? roles[0] ?? "VIEWER"
   );
   const [allBuckets, setAllBuckets] = useState(share?.allBuckets ?? false);
   const [grants, setGrants] = useState<GrantRow[]>(share?.grants ?? []);
   const [submitted, setSubmitted] = useState(false);
   const [problem, setProblem] = useState<string | null>(null);
   const save = useSaveShare();
   const check = {
      buckets,
      myRole,
      originals: share?.grants,
      serverRole: role,
   };
   const [invalid] = accessErrors(grants, { ...check, drafts: true });
   const aboveShare = grants.find((g) => rankOf(g.role) > rankOf(role));

   const summary = !submitted
      ? null
      : (problem ??
        (subject === null
           ? "Choose a user or role to share with."
           : aboveShare
             ? `Access to ${aboveShare.bucketName} can't be higher than ${ROLE_LABELS[role]}.`
             : invalid
               ? accessSummaryError(invalid)
               : tooManyBuckets(grants)
                 ? TOO_MANY_BUCKETS
                 : !allBuckets && grants.length === 0
                   ? "Choose buckets, or share every bucket."
                   : null));

   const submit = (event: FormEvent) => {
      event.preventDefault();
      setSubmitted(true);
      setProblem(null);
      const committed = commitDrafts(grants, check);
      setGrants(committed);
      const [refused] = accessErrors(committed, { ...check, drafts: true });
      if (
         !subject ||
         refused ||
         tooManyBuckets(committed) ||
         committed.some((g) => rankOf(g.role) > rankOf(role)) ||
         (!allBuckets && committed.length === 0)
      )
         return;
      save.mutate(
         {
            serverId: server.id,
            shareId: share?.id,
            subject: subject.subject,
            share: {
               role,
               allBuckets,
               grants: allBuckets
                  ? []
                  : grantPayload(committed).map((g) => ({
                       ...g,
                       role: g.role as GrantableRole,
                    })),
            },
         },
         {
            onSuccess: onClose,
            onError: (error) => setProblem(errorMessage(error)),
         }
      );
   };

   return (
      <FormDialog
         onClose={onClose}
         isPending={save.isPending}
         title={share ? `Access for ${share.subjectName}` : "Share server"}
         description={
            share
               ? `${share.subject.type === "role" ? "Everyone with this role" : "This user"} on ${server.name}`
               : `Give a user, or everyone with a role, access to ${server.name}. They never see the credentials.`
         }
         contentClassName="max-w-lg"
         bodyClassName="flex flex-col gap-5"
         onSubmit={submit}
         submitLabel={share ? "Save" : "Share"}
         submitDisabled={roles.length === 0}
      >
         {!share && (
            <Field label="Share with">
               <SubjectPicker
                  value={subject}
                  onChange={setSubject}
                  disabled={save.isPending}
               />
            </Field>
         )}
         <Field label="Access level">
            <RoleSelect
               value={role}
               roles={roles}
               onChange={setRole}
               label="Access level"
               disabled={save.isPending}
            />
         </Field>
         <label className="flex items-start gap-3 text-sm">
            <Checkbox
               checked={allBuckets}
               disabled={save.isPending}
               onCheckedChange={(checked) => setAllBuckets(checked === true)}
               className="mt-0.5"
            />
            <span className="flex flex-col gap-0.5">
               <span className="font-medium text-viewerblack">
                  Every bucket
               </span>
               <span className="text-viewertext">
                  Includes buckets added later. Leave this off to choose buckets
                  and folders.
               </span>
            </span>
         </label>
         <div className={cn(allBuckets && "hidden")}>
            <BucketAccessPicker
               serverId={server.id}
               serverName={server.name}
               label="Bucket access"
               heading="Buckets"
               myRole={myRole}
               buckets={buckets}
               isLoading={isBucketsLoading}
               value={grants}
               onChange={setGrants}
               original={share?.grants}
               serverRole={role}
               showErrors={submitted}
               disabled={save.isPending}
            />
         </div>
         {summary && (
            <p role="alert" className="text-sm text-viewerstrongred">
               {summary}
            </p>
         )}
      </FormDialog>
   );
};

export default ShareDialog;
export { SubjectIcon };
