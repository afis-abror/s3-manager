import Wordmark from "@/components/Brand/wordmark";
import { PRODUCT_NAME } from "@s3m/shared";
import type { ReactNode } from "react";

type AuthLayoutProps = { children: ReactNode };

const AuthLayout = ({ children }: AuthLayoutProps) => (
   <div className="flex min-h-dvh w-full min-w-0 flex-col bg-viewergray">
      <main className="flex min-w-0 flex-1 flex-col px-6 py-8 sm:px-10">
         <header className="flex items-center pb-6">
            <Wordmark />
         </header>
         <div className="flex flex-1 flex-col items-center justify-center py-8">
            <div className="flex w-full max-w-[380px] flex-col gap-6 rounded-xl border border-viewerborder bg-viewerwhite p-6 shadow-sm sm:p-8 [overflow-wrap:anywhere]">
               {children}
            </div>
         </div>
         <footer className="pt-6 text-center text-sm text-viewertext">
            {PRODUCT_NAME} · accounts are created by your administrator
         </footer>
      </main>
   </div>
);

type StepHeaderProps = { title: string; children: ReactNode };

const StepHeader = ({ title, children }: StepHeaderProps) => (
   <div className="flex flex-col gap-2 text-center">
      <h1 className="text-balance text-2xl font-semibold tracking-tight text-viewerblack">
         {title}
      </h1>
      <p className="text-balance text-sm text-viewertext">{children}</p>
   </div>
);

export { AuthLayout, StepHeader };
