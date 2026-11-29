import Wordmark from "@/components/Brand/wordmark";
import type { ReactNode } from "react";
import AccessPanel from "./access-panel";

type AuthLayoutProps = { children: ReactNode };

// form on the left where the eye starts; the product preview on the right, wide screens only
const AuthLayout = ({ children }: AuthLayoutProps) => (
   <div className="flex min-h-dvh w-full min-w-0 bg-viewerwhite">
      <main className="flex min-w-0 flex-1 flex-col px-6 py-8 sm:px-10 lg:max-w-[560px] lg:px-14">
         <header className="flex items-center">
            <Wordmark />
         </header>
         <div className="flex flex-1 flex-col justify-center py-12">
            <div className="flex w-full max-w-[360px] flex-col gap-8 [overflow-wrap:anywhere] max-lg:mx-auto">
               {children}
            </div>
         </div>
         <footer className="text-sm text-viewertext max-lg:text-center">
            No account yet? Your administrator creates them.
         </footer>
      </main>
      <AccessPanel />
   </div>
);

type StepHeaderProps = { title: string; children: ReactNode };

const StepHeader = ({ title, children }: StepHeaderProps) => (
   <div className="flex flex-col gap-2 max-lg:text-center">
      <h1 className="text-balance text-3xl font-semibold tracking-tight text-viewerblack">
         {title}
      </h1>
      <p className="text-pretty text-sm leading-relaxed text-viewertext">
         {children}
      </p>
   </div>
);

export { AuthLayout, StepHeader };
