import PasswordInput from "@/components/Auth/password-input";
import Field from "@/components/form-field";
import FormError from "@/components/Modals/form-error";
import { changePassword } from "@/lib/auth";
import { errorMessage } from "@/lib/api";
import useApiMutation from "@/lib/hooks/mutations/useApiMutation";
import { queryKeys } from "@/lib/query-keys";
import { PASSWORD_MIN_LENGTH, passwordSchema } from "@s3m/shared";
import { Button } from "@s3m/ui/components/button";
import { toast } from "@s3m/ui/components/toast";
import { useState, type FormEvent } from "react";
import SettingsCard, { FORM_GRID } from "./card";

type Input = { current: string; next: string };

const PasswordForm = () => {
   const [current, setCurrent] = useState("");
   const [next, setNext] = useState("");
   const [error, setError] = useState<string | null>(null);

   const save = useApiMutation<void, Error, Input>({
      request: (input) => changePassword(input.current, input.next),
      success: () => {
         setCurrent("");
         setNext("");
         toast.success("Password updated");
      },
      invalidates: ({ scope }) => [queryKeys.sessions(scope.userId)],
      failure: ({ error: caught }) => setError(errorMessage(caught)),
   });

   const submit = (event: FormEvent) => {
      event.preventDefault();
      const parsed = passwordSchema.safeParse(next);
      if (!parsed.success) {
         setError(parsed.error.issues[0]?.message ?? "Enter a password.");
         return;
      }
      setError(null);
      save.mutate({ current, next: parsed.data });
   };

   const ready = next.length > 0 && current.length > 0;

   return (
      <form onSubmit={submit} className="flex flex-col gap-4">
         <div className={FORM_GRID}>
            <div className="min-w-0">
               <Field
                  label="Current password"
                  htmlFor="current-password"
                  className="gap-2"
               >
                  <PasswordInput
                     id="current-password"
                     autoComplete="current-password"
                     value={current}
                     disabled={save.isPending}
                     onChange={(event) => {
                        setCurrent(event.target.value);
                        if (error) setError(null);
                     }}
                  />
               </Field>
            </div>
            <Field
               label="New password"
               htmlFor="new-password"
               className="gap-2"
            >
               <PasswordInput
                  id="new-password"
                  autoComplete="new-password"
                  value={next}
                  disabled={save.isPending}
                  aria-invalid={error ? true : undefined}
                  aria-describedby="new-password-message"
                  onChange={(event) => {
                     setNext(event.target.value);
                     if (error) setError(null);
                  }}
               />
               <FormError
                  id="new-password-message"
                  hint={`At least ${PASSWORD_MIN_LENGTH} characters.`}
               >
                  {error}
               </FormError>
            </Field>
         </div>
         <div className="flex justify-end">
            <Button
               type="submit"
               className="w-44 max-w-full"
               loading={save.isPending}
               disabled={!ready}
            >
               Change password
            </Button>
         </div>
      </form>
   );
};

const PasswordCard = () => (
   <SettingsCard
      title="Password"
      description="Change the password you sign in with. Changing it signs out your other devices."
   >
      <div className="flex min-h-64 flex-col @xl:min-h-44">
         <PasswordForm />
      </div>
   </SettingsCard>
);

export default PasswordCard;
