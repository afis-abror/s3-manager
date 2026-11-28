import PasswordInput from "@/components/Auth/password-input";
import Field from "@/components/form-field";
import { ConfirmDialog } from "@/components/Modals/confirm-dialog";
import { FormDialog } from "@/components/Modals/form-dialog";
import QueryStatus from "@/components/query-status";
import SettingsCard from "@/components/Settings/card";
import { errorMessage } from "@/lib/api";
import { useSession } from "@/lib/auth";
import {
   useAdminRoles,
   useAdminUsers,
   useCreateUser,
   useDeleteUser,
   useUpdateUser,
} from "@/lib/hooks/queries/admin";
import { PASSWORD_MIN_LENGTH, type RoleInfo, type UserInfo } from "@s3m/shared";
import { Badge } from "@s3m/ui/components/badge";
import { Button } from "@s3m/ui/components/button";
import { Input } from "@s3m/ui/components/input";
import {
   Select,
   SelectContent,
   SelectItem,
   SelectTrigger,
   SelectValue,
} from "@s3m/ui/components/select";
import { Skeleton } from "@s3m/ui/components/skeleton";
import { UserRoundPlus } from "lucide-react";
import { useState, type FormEvent } from "react";

type RolePickerProps = {
   roles: RoleInfo[];
   value: string;
   onChange: (id: string) => void;
   disabled?: boolean;
};

const RolePicker = ({ roles, value, onChange, disabled }: RolePickerProps) => (
   <Select value={value} onValueChange={onChange} disabled={disabled}>
      <SelectTrigger aria-label="Role">
         <SelectValue placeholder="Choose a role" />
      </SelectTrigger>
      <SelectContent>
         {roles.map((role) => (
            <SelectItem
               key={role.id}
               value={role.id}
               description={role.description || undefined}
            >
               {role.name}
            </SelectItem>
         ))}
      </SelectContent>
   </Select>
);

type UserDialogProps = {
   user: UserInfo | null;
   roles: RoleInfo[];
   onClose: () => void;
};

const UserDialog = ({ user, roles, onClose }: UserDialogProps) => {
   const [username, setUsername] = useState(user?.username ?? "");
   const [name, setName] = useState(user?.name ?? "");
   const [email, setEmail] = useState(user?.email ?? "");
   const [roleId, setRoleId] = useState(user?.roleId ?? "user");
   const [password, setPassword] = useState("");
   const [error, setError] = useState<string | null>(null);
   const create = useCreateUser();
   const update = useUpdateUser();
   const pending = create.isPending || update.isPending;

   const submit = (event: FormEvent) => {
      event.preventDefault();
      setError(null);
      if (!user && !username.trim()) {
         setError("Enter a username.");
         return;
      }
      if ((!user || password) && password.length < PASSWORD_MIN_LENGTH) {
         setError(`Passwords need at least ${PASSWORD_MIN_LENGTH} characters.`);
         return;
      }
      const onError = (err: Error) => setError(errorMessage(err));
      if (user) {
         update.mutate(
            {
               id: user.id,
               name,
               email,
               roleId,
               ...(password ? { password } : {}),
            },
            { onSuccess: onClose, onError }
         );
      } else {
         create.mutate(
            { username: username.trim(), name, email, roleId, password },
            { onSuccess: onClose, onError }
         );
      }
   };

   return (
      <FormDialog
         onClose={onClose}
         isPending={pending}
         title={user ? `Edit ${user.username}` : "New user"}
         description={
            user
               ? "Setting a new password signs them out everywhere."
               : "Share the username and password with them yourself; no email is sent."
         }
         bodyClassName="flex flex-col gap-4"
         formAutoComplete="off"
         onSubmit={submit}
         submitLabel={user ? "Save" : "Create user"}
      >
         <Field label="Username" htmlFor="user-username">
            <Input
               id="user-username"
               value={username}
               disabled={Boolean(user) || pending}
               autoCapitalize="none"
               spellCheck={false}
               onChange={(event) => setUsername(event.target.value)}
            />
         </Field>
         <Field label="Name" htmlFor="user-name">
            <Input
               id="user-name"
               value={name}
               disabled={pending}
               placeholder={username || undefined}
               onChange={(event) => setName(event.target.value)}
            />
         </Field>
         <Field label="Email (optional)" htmlFor="user-email">
            <Input
               id="user-email"
               type="email"
               value={email}
               disabled={pending}
               onChange={(event) => setEmail(event.target.value)}
            />
         </Field>
         <Field label="Role">
            <RolePicker
               roles={roles}
               value={roleId}
               onChange={setRoleId}
               disabled={pending}
            />
         </Field>
         <Field
            label={user ? "New password (optional)" : "Password"}
            htmlFor="user-password"
         >
            <PasswordInput
               id="user-password"
               autoComplete="new-password"
               value={password}
               disabled={pending}
               onChange={(event) => setPassword(event.target.value)}
            />
         </Field>
         {error && (
            <p role="alert" className="text-sm text-viewerstrongred">
               {error}
            </p>
         )}
      </FormDialog>
   );
};

type Pending =
   | { kind: "edit"; user: UserInfo | null }
   | { kind: "delete"; user: UserInfo }
   | null;

const UsersAdmin = () => {
   const users = useAdminUsers();
   const roles = useAdminRoles();
   const update = useUpdateUser();
   const remove = useDeleteUser();
   const { data: session } = useSession();
   const me = session?.user.id;
   const [pending, setPending] = useState<Pending>(null);
   const [deleteError, setDeleteError] = useState<string | null>(null);

   return (
      <SettingsCard
         flush
         title="Users"
         description="Everyone who can sign in. A user's role decides what they can do across the instance; sharing decides which servers they see."
         action={
            <Button
               size="sm"
               disabled={!roles.data}
               onClick={() => setPending({ kind: "edit", user: null })}
            >
               <UserRoundPlus aria-hidden="true" />
               New user
            </Button>
         }
      >
         <QueryStatus
            error={users.error}
            loading={users.isLoading}
            title="Couldn't load users"
            className="min-h-48"
            retrying={users.isFetching}
            onRetry={() => void users.refetch()}
            skeleton={
               <div aria-busy="true" className="flex flex-col gap-3 p-6">
                  <Skeleton className="h-4 w-1/2" />
                  <Skeleton className="h-4 w-2/3" />
               </div>
            }
         >
            <ul className="divide-y divide-viewerborder">
               {(users.data ?? []).map((user) => (
                  <li
                     key={user.id}
                     className="flex min-h-14 flex-wrap items-center gap-x-3 gap-y-1 px-6 py-3 text-sm"
                  >
                     <span className="flex min-w-0 flex-1 basis-56 flex-col">
                        <span className="flex min-w-0 items-center gap-2">
                           <span className="truncate font-medium text-viewerblack">
                              {user.username}
                           </span>
                           {user.id === me && <Badge>You</Badge>}
                           {user.disabled && <Badge>Disabled</Badge>}
                        </span>
                        <span className="truncate text-viewertext">
                           {[
                              user.name !== user.username ? user.name : null,
                              user.email,
                           ]
                              .filter(Boolean)
                              .join(" · ") || "No name or email"}
                        </span>
                     </span>
                     <Badge>{user.roleName}</Badge>
                     <span className="flex shrink-0 gap-1">
                        <Button
                           type="button"
                           variant="ghost"
                           size="sm"
                           disabled={!roles.data}
                           onClick={() => setPending({ kind: "edit", user })}
                        >
                           Edit
                        </Button>
                        <Button
                           type="button"
                           variant="ghost"
                           size="sm"
                           disabled={user.id === me || update.isPending}
                           onClick={() =>
                              update.mutate({
                                 id: user.id,
                                 disabled: !user.disabled,
                              })
                           }
                        >
                           {user.disabled ? "Enable" : "Disable"}
                        </Button>
                        <Button
                           type="button"
                           variant="ghost"
                           size="sm"
                           disabled={user.id === me}
                           onClick={() => {
                              setDeleteError(null);
                              setPending({ kind: "delete", user });
                           }}
                        >
                           Delete
                        </Button>
                     </span>
                  </li>
               ))}
            </ul>
         </QueryStatus>
         {pending?.kind === "edit" && roles.data && (
            <UserDialog
               user={pending.user}
               roles={roles.data}
               onClose={() => setPending(null)}
            />
         )}
         {pending?.kind === "delete" && (
            <ConfirmDialog
               title={`Delete ${pending.user.username}?`}
               description="Their sessions and shares go with them. Users who own servers can't be deleted; disable them instead."
               confirmLabel="Delete user"
               error={deleteError}
               isPending={remove.isPending}
               onClose={() => setPending(null)}
               onConfirm={() =>
                  remove.mutate(
                     { id: pending.user.id },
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

export default UsersAdmin;
