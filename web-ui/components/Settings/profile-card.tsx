import Field from "@/components/form-field";
import FormError from "@/components/Modals/form-error";
import { authClient } from "@/lib/auth";
import useUpdateProfile from "@/lib/hooks/mutations/user/useUpdateProfile";
import { PROFILE_NAME_MAX, profileNameSchema } from "@s3m/shared";
import { Button } from "@s3m/ui/components/button";
import { Input } from "@s3m/ui/components/input";
import { useEffect, useState, type FormEvent } from "react";
import SettingsCard, { FORM_GRID } from "./card";

const ProfileCard = () => {
   const { data: session } = authClient.useSession();
   const user = session?.user;
   const currentName = user?.name ?? "";

   const [name, setName] = useState(currentName);
   const [nameError, setNameError] = useState<string | null>(null);
   const update = useUpdateProfile();

   useEffect(() => setName(currentName), [currentName]);

   const dirty = name.trim() !== currentName;

   const submitName = (event: FormEvent) => {
      event.preventDefault();
      const parsed = profileNameSchema.safeParse(name);
      if (!parsed.success) {
         setNameError(
            "Enter a name of up to " + PROFILE_NAME_MAX + " characters."
         );
         return;
      }
      setNameError(null);
      update.mutate({ name: parsed.data });
   };

   return (
      <SettingsCard
         title="Profile"
         description="How you appear to the people you share servers with and in activity logs."
      >
         <form onSubmit={submitName} className="flex flex-col gap-4">
            <div className={FORM_GRID}>
               <Field label="Name" htmlFor="profile-name" className="gap-2">
                  <Input
                     id="profile-name"
                     value={name}
                     disabled={!user}
                     maxLength={PROFILE_NAME_MAX}
                     autoComplete="name"
                     aria-invalid={nameError ? true : undefined}
                     aria-describedby="profile-name-message"
                     onChange={(event) => {
                        setName(event.target.value);
                        if (nameError) setNameError(null);
                     }}
                  />
                  <FormError id="profile-name-message">{nameError}</FormError>
               </Field>
               <Field
                  label="Username"
                  htmlFor="profile-username"
                  className="gap-2"
               >
                  <Input
                     id="profile-username"
                     value={user?.username ?? ""}
                     disabled
                     readOnly
                     aria-describedby="profile-username-message"
                  />
                  <p
                     id="profile-username-message"
                     className="min-h-5 text-xs leading-5 break-words text-viewertext"
                  >
                     Role: {user?.roleName ?? "…"}. Ask an administrator to
                     change your username or role.
                  </p>
               </Field>
            </div>
            <div className="flex justify-end">
               <Button
                  type="submit"
                  loading={!user || update.isPending}
                  disabled={!user || !dirty}
               >
                  Save
               </Button>
            </div>
         </form>
      </SettingsCard>
   );
};

export default ProfileCard;
