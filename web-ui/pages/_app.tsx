import Router from "next/router";
import { installNavigationGuard } from "@/lib/navigation-guard";
import CommandMenu from "@/components/CommandMenu";
import ModalManager from "@/components/Modals/modal-manager";
import AuthGuard from "@/components/Session/auth-guard";
import ErrorBoundary from "@s3m/ui/error-boundary";
import SessionManager from "@/components/Session/session-manager";
import HelpDialog from "@/components/Shortcuts/help-dialog";
import { ModalProvider } from "@/lib/contexts/modal-context";
import { getQueryClient } from "@/lib/query-client";
import { ShortcutsProvider } from "@/lib/shortcuts";
import { PRODUCT_NAME } from "@s3m/shared";
import { FAVICON_LINKS } from "@s3m/ui/components/favicon-links";
import { SidebarProvider } from "@s3m/ui/components/sidebar";
import Toaster from "@s3m/ui/components/toast";
import { TooltipProvider } from "@s3m/ui/components/tooltip";
import "../packages/ui/styles/globals.css";
import { inter } from "@s3m/ui/lib/fonts";
import { QueryClientProvider } from "@tanstack/react-query";
import type { NextPage } from "next";
import type { AppProps } from "next/app";
import Head from "next/head";
import { ReactElement, ReactNode, useEffect, useState } from "react";

type NextPageWithLayout<P = Record<string, never>, IP = P> = NextPage<P, IP> & {
   getLayout?: (page: ReactElement) => ReactNode;
};

type AppPropsWithLayout = AppProps & { Component: NextPageWithLayout };

const App = ({ Component, pageProps, router }: AppPropsWithLayout) => {
   useEffect(
      () => (Router.router ? installNavigationGuard(Router.router) : undefined),
      []
   );
   const [queryClient] = useState(getQueryClient);
   const getLayout = Component.getLayout ?? ((page) => page);

   return (
      <QueryClientProvider client={queryClient}>
         <Head>
            <meta charSet="utf-8" />
            <meta
               name="viewport"
               content="width=device-width, initial-scale=1, interactive-widget=resizes-content"
            />
            <meta name="color-scheme" content="only light" />
            <meta name="theme-color" content="#3658c1" />
            <meta name="application-name" content={PRODUCT_NAME} />
            <meta name="apple-mobile-web-app-title" content={PRODUCT_NAME} />
            {FAVICON_LINKS}
            <style>{`:root{--font-inter:${inter.style.fontFamily}}`}</style>
         </Head>
         <ErrorBoundary resetKey={router.asPath}>
            <ModalProvider>
               <SessionManager />
               <AuthGuard>
                  <TooltipProvider>
                     <ShortcutsProvider>
                        <SidebarProvider>
                           {getLayout(<Component {...pageProps} />)}
                           <CommandMenu />
                           <ModalManager />
                           <Toaster />
                           <HelpDialog />
                        </SidebarProvider>
                     </ShortcutsProvider>
                  </TooltipProvider>
               </AuthGuard>
            </ModalProvider>
         </ErrorBoundary>
      </QueryClientProvider>
   );
};

export default App;
export type { NextPageWithLayout };
