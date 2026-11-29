import Callout from "@/components/callout";
import Field from "@/components/form-field";
import { AuthLayout, StepHeader } from "./auth-layout";
import { loginNotice } from "./login-notice";
import PasswordInput from "./password-input";
import { errorMessage } from "@/lib/api";
import { signIn } from "@/lib/auth";
import { afterLoginPath } from "@/lib/auth-redirect";
import { Button } from "@s3m/ui/components/button";
import { Input } from "@s3m/ui/components/input";
import { useRouter } from "next/router";
import { useRef, useState, type FormEvent } from "react";

const LoginForm = () => {
   const router = useRouter();
   const [username, setUsername] = useState("");
   const [password, setPassword] = useState("");
   const [error, setError] = useState<string | null>(null);
   const [pending, setPending] = useState(false);
   const passwordRef = useRef<HTMLInputElement>(null);
   const notice = loginNotice(router.query);

   const submit = async (event: FormEvent<HTMLFormElement>) => {
      event.preventDefault();
      if (pending) return;
      if (!username.trim() || !password) {
         setError("Enter your username and password.");
         return;
      }
      setPending(true);
      setError(null);
      try {
         await signIn(username.trim(), password);
         await router.replace(afterLoginPath(router.query.next));
      } catch (err) {
         setError(errorMessage(err));
         setPending(false);
         passwordRef.current?.select();
      }
   };

   return (
      <AuthLayout>
         <StepHeader title="Welcome back">
            Log in with the username and password your administrator gave you.
         </StepHeader>
         {notice && (
            <Callout role="status">
               <p>{notice}</p>
            </Callout>
         )}
         <form
            onSubmit={(event) => void submit(event)}
            noValidate
            className="flex flex-col gap-5"
         >
            <Field label="Username" htmlFor="login-username">
               <Input
                  id="login-username"
                  name="username"
                  autoComplete="username"
                  autoCapitalize="none"
                  spellCheck={false}
                  autoFocus
                  value={username}
                  onChange={(event) => setUsername(event.target.value)}
                  disabled={pending}
               />
            </Field>
            <Field label="Password" htmlFor="login-password">
               <PasswordInput
                  id="login-password"
                  name="password"
                  autoComplete="current-password"
                  ref={passwordRef}
                  value={password}
                  onChange={(event) => setPassword(event.target.value)}
                  disabled={pending}
                  aria-invalid={error ? true : undefined}
                  aria-describedby={error ? "login-error" : undefined}
               />
            </Field>
            {error && (
               <p
                  id="login-error"
                  role="alert"
                  className="text-sm text-viewerstrongred"
               >
                  {error}
               </p>
            )}
            <Button
               type="submit"
               size="lg"
               className="mt-1 w-full"
               disabled={pending}
            >
               {pending ? "Logging in…" : "Log in"}
            </Button>
         </form>
      </AuthLayout>
   );
};

export default LoginForm;
