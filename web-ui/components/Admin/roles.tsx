import Field from "@/components/form-field";
import { ConfirmDialog } from "@/components/Modals/confirm-dialog";
import { FormDialog } from "@/components/Modals/form-dialog";
import QueryStatus from "@/components/query-status";
import SettingsCard from "@/components/Settings/card";
import { errorMessage } from "@/lib/api";
import { useSession } from "@/lib/auth";
import {
   useAdminRoles,
   useDeleteRole,
   usePermissionCatalog,
   useSaveRole,
} from "@/lib/hooks/queries/admin";
import type { GlobalPermission, RoleInfo } from "@s3m/shared";
import { Badge } from "@s3m/ui/components/badge";
import { Button } from "@s3m/ui/components/button";
import { Checkbox } from "@s3m/ui/components/checkbox";
import { Input } from "@s3m/ui/components/input";
import { Skeleton } from "@s3m/ui/components/skeleton";
import { Plus } from "lucide-react";
import { useState, type FormEvent } from "react";

type RoleDialogProps = { role: RoleInfo | null; onClose: () => void };

const RoleDialog = ({ role, onClose }: RoleDialogProps) => {
   const catalog = usePermissionCatalog();
   const { data: session } = useSession();
   const held = new Set(session?.user.permissions ?? []);
   const [name, setName] = useState(role?.name ?? "");
   const [description, setDescription] = useState(role?.description ?? "");
   const [permissions, setPermissions] = useState<Set<GlobalPermission>>(
      new Set(role?.permissions ?? [])
   );
   const [error, setError] = useState<string | null>(null);
   const save = useSaveRole();
   const builtin = role?.builtin ?? false;

   const toggle = (id: GlobalPermission, on: boolean) =>
      setPermissions((current) => {
         const next = new Set(current);
         if (on) next.add(id);
         else next.delete(id);
         return next;
      });

   const submit = (event: FormEvent) => {
      event.preventDefault();
      setError(null);
      if (!name.trim()) {
         setError("Enter a role name.");
         return;
      }
      save.mutate(
         {
            id: role?.id,
            name: name.trim(),
            description,
            permissions: [...permissions],
         },
         { onSuccess: onClose, onError: (err) => setError(errorMessage(err)) }
      );
   };

   return (
      <FormDialog
         onClose={onClose}
         isPending={save.isPending}
         title={role ? `Edit ${role.name}` : "New role"}
         description="A role is a set of permissions. Every user holds exactly one."
         contentClassName="max-w-lg"
         bodyClassName="flex flex-col gap-4"
         onSubmit={submit}
         submitLabel={role ? "Save" : "Create role"}
      >
         <Field label="Name" htmlFor="role-name">
            <Input
               id="role-name"
               value={name}
               disabled={builtin || save.isPending}
               onChange={(event) => setName(event.target.value)}
            />
         </Field>
         <Field label="Description" htmlFor="role-description">
            <Input
               id="role-description"
               value={description}
               disabled={save.isPending}
               onChange={(event) => setDescription(event.target.value)}
            />
         </Field>
         <fieldset className="flex flex-col gap-3">
            <legend className="mb-2 text-sm font-medium text-viewerblack">
               Permissions
            </legend>
            {catalog.isLoading && <Skeleton className="h-24 w-full" />}
            {(catalog.data ?? []).map((p) => {
               const grantable = held.has(p.id);
               return (
                  <label
                     key={p.id}
                     className="flex items-start gap-3 text-sm"
                     title={
                        grantable
                           ? undefined
                           : "You can only grant permissions you hold"
                     }
                  >
                     <Checkbox
                        checked={permissions.has(p.id)}
                        disabled={
                           save.isPending ||
                           (!grantable && !permissions.has(p.id))
                        }
                        onCheckedChange={(checked) =>
                           toggle(p.id, checked === true)
                        }
                        className="mt-0.5"
                     />
                     <span className="flex flex-col gap-0.5">
                        <code className="text-xs text-viewerblack">{p.id}</code>
                        <span className="text-viewertext">{p.description}</span>
                     </span>
                  </label>
               );
            })}
         </fieldset>
         {error && (
            <p role="alert" className="text-sm text-viewerstrongred">
               {error}
            </p>
         )}
      </FormDialog>
   );
};

type Pending =
   | { kind: "edit"; role: RoleInfo | null }
   | { kind: "delete"; role: RoleInfo }
   | null;

const RolesAdmin = () => {
   const roles = useAdminRoles();
   const remove = useDeleteRole();
   const [pending, setPending] = useState<Pending>(null);
   const [deleteError, setDeleteError] = useState<string | null>(null);

   return (
      <SettingsCard
         flush
         title="Roles"
         description="admin holds every permission and can't change. user is the default for new accounts; you can change what it grants."
         action={
            <Button
               size="sm"
               onClick={() => setPending({ kind: "edit", role: null })}
            >
               <Plus aria-hidden="true" />
               New role
            </Button>
         }
      >
         <QueryStatus
            error={roles.error}
            loading={roles.isLoading}
            title="Couldn't load roles"
            className="min-h-48"
            retrying={roles.isFetching}
            onRetry={() => void roles.refetch()}
            skeleton={
               <div aria-busy="true" className="flex flex-col gap-3 p-6">
                  <Skeleton className="h-4 w-1/2" />
               </div>
            }
         >
            <ul className="divide-y divide-viewerborder">
               {(roles.data ?? []).map((role) => (
                  <li
                     key={role.id}
                     className="flex min-h-14 flex-wrap items-center gap-x-3 gap-y-1 px-6 py-3 text-sm"
                  >
                     <span className="flex min-w-0 flex-1 basis-56 flex-col">
                        <span className="flex min-w-0 items-center gap-2">
                           <span className="truncate font-medium text-viewerblack">
                              {role.name}
                           </span>
                           {role.builtin && <Badge>Built in</Badge>}
                           <span className="text-viewertext">
                              {role.userCount}{" "}
                              {role.userCount === 1 ? "user" : "users"}
                           </span>
                        </span>
                        <span
                           className="truncate text-viewertext"
                           title={role.permissions.join(", ")}
                        >
                           {role.permissions.length === 0
                              ? "No permissions"
                              : role.permissions.join(", ")}
                        </span>
                     </span>
                     <span className="flex shrink-0 gap-1">
                        <Button
                           type="button"
                           variant="ghost"
                           size="sm"
                           disabled={role.id === "admin"}
                           onClick={() => setPending({ kind: "edit", role })}
                        >
                           Edit
                        </Button>
                        <Button
                           type="button"
                           variant="ghost"
                           size="sm"
                           disabled={role.builtin || role.userCount > 0}
                           title={
                              role.userCount > 0
                                 ? "Move its users to another role first"
                                 : undefined
                           }
                           onClick={() => {
                              setDeleteError(null);
                              setPending({ kind: "delete", role });
                           }}
                        >
                           Delete
                        </Button>
                     </span>
                  </li>
               ))}
            </ul>
         </QueryStatus>
         {pending?.kind === "edit" && (
            <RoleDialog role={pending.role} onClose={() => setPending(null)} />
         )}
         {pending?.kind === "delete" && (
            <ConfirmDialog
               title={`Delete the ${pending.role.name} role?`}
               description="Servers shared with this role stop being shared with it."
               confirmLabel="Delete role"
               error={deleteError}
               isPending={remove.isPending}
               onClose={() => setPending(null)}
               onConfirm={() =>
                  remove.mutate(
                     { id: pending.role.id },
                     {
                        onSuccess: () => setPending(null),
                        onError: (err) => setDeleteError(errorMessage(err)),
                     }
                  )
               }
            />
         )}
      </SettingsCard>
   );
};

export default RolesAdmin;
