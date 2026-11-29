"use client";

import { MenuIcon, PanelLeftIcon } from "lucide-react";
import * as React from "react";

import { Button } from "@s3m/ui/components/button";
import { cn } from "@s3m/ui/lib/utils";

const SIDEBAR_DESKTOP_QUERY = "(min-width: 64rem)";

const SIDEBAR_OPEN_KEY = "s3m.sidebar-open";

const SIDEBAR_BASE =
   "fixed inset-y-0 left-0 z-50 flex min-h-0 w-[min(20rem,88vw)] shrink-0 flex-col border-r border-viewerborder bg-viewerpanel shadow-xl motion-reduce:transition-none lg:static lg:z-auto lg:w-[17rem] lg:translate-x-0 lg:visible lg:shadow-none";

const SIDEBAR_ENTER =
   "visible translate-x-0 [transition:transform_200ms_ease-out,visibility_0s_linear_0s]";

const SIDEBAR_LEAVE =
   "pointer-events-none invisible -translate-x-full [transition:transform_200ms_ease-out,visibility_0s_linear_200ms] lg:pointer-events-auto motion-reduce:transition-none";

function useIsDesktop() {
   const [isDesktop, setIsDesktop] = React.useState(false);

   React.useEffect(() => {
      const query = window.matchMedia(SIDEBAR_DESKTOP_QUERY);
      const update = () => setIsDesktop(query.matches);
      update();
      query.addEventListener("change", update);
      return () => query.removeEventListener("change", update);
   }, []);

   return isDesktop;
}

type SidebarContextProps = {
   open: boolean;
   openMobile: boolean;
   setOpenMobile: (open: boolean) => void;
   isDesktop: boolean;
   toggleSidebar: () => void;
};

const SidebarContext = React.createContext<SidebarContextProps | null>(null);

function useSidebar() {
   const context = React.useContext(SidebarContext);
   if (!context) {
      throw new Error("useSidebar must be used within a SidebarProvider.");
   }

   return context;
}

function SidebarProvider({
   className,
   children,
   ...props
}: React.ComponentProps<"div">) {
   const [open, setOpen] = React.useState(true);
   const [openMobile, setOpenMobile] = React.useState(false);
   const isDesktop = useIsDesktop();
   const persistOpen = React.useRef(false);

   const toggleSidebar = React.useCallback(() => {
      if (isDesktop) {
         persistOpen.current = true;
         setOpen((current) => !current);
      } else {
         setOpenMobile((current) => !current);
      }
   }, [isDesktop]);

   React.useEffect(() => {
      if (isDesktop) setOpenMobile(false);
   }, [isDesktop]);

   React.useEffect(() => {
      const saved = window.localStorage.getItem(SIDEBAR_OPEN_KEY);
      if (saved !== null) setOpen(saved === "true");
   }, []);

   React.useEffect(() => {
      if (persistOpen.current)
         window.localStorage.setItem(SIDEBAR_OPEN_KEY, String(open));
   }, [open]);

   const contextValue = React.useMemo<SidebarContextProps>(
      () => ({
         open,
         openMobile,
         setOpenMobile,
         isDesktop,
         toggleSidebar,
      }),
      [open, openMobile, isDesktop, toggleSidebar]
   );

   return (
      <SidebarContext.Provider value={contextValue}>
         <div className={cn("flex min-h-svh w-full", className)} {...props}>
            {children}
         </div>
      </SidebarContext.Provider>
   );
}

const FOCUSABLE =
   'a[href],button:not([disabled]),input:not([disabled]),select:not([disabled]),textarea:not([disabled]),[tabindex]:not([tabindex="-1"])';

function Sidebar({
   className,
   children,
   ...props
}: React.ComponentProps<"aside">) {
   const { open, openMobile, setOpenMobile } = useSidebar();
   const ref = React.useRef<HTMLElement>(null);
   const opener = React.useRef<HTMLElement | null>(null);

   React.useEffect(() => {
      const panel = ref.current;
      if (!openMobile || !panel) return;

      opener.current =
         document.activeElement instanceof HTMLElement
            ? document.activeElement
            : null;
      const focusables = () =>
         Array.from(panel.querySelectorAll<HTMLElement>(FOCUSABLE));
      (focusables()[0] ?? panel).focus();

      const onKeyDown = (event: KeyboardEvent) => {
         if (event.key === "Escape") {
            if (event.defaultPrevented) return;
            event.preventDefault();
            setOpenMobile(false);
            return;
         }
         if (event.key !== "Tab") return;
         const items = focusables();
         const first = items[0];
         const last = items[items.length - 1];
         if (!first || !last) {
            event.preventDefault();
            return;
         }
         const active = document.activeElement;
         if (!event.shiftKey && (active === last || !panel.contains(active))) {
            event.preventDefault();
            first.focus();
         } else if (
            event.shiftKey &&
            (active === first || !panel.contains(active))
         ) {
            event.preventDefault();
            last.focus();
         }
      };

      document.addEventListener("keydown", onKeyDown);
      return () => {
         document.removeEventListener("keydown", onKeyDown);
         opener.current?.focus();
         opener.current = null;
      };
   }, [openMobile, setOpenMobile]);

   return (
      <>
         <button
            type="button"
            aria-label="Close the sidebar"
            aria-hidden={!openMobile}
            tabIndex={openMobile ? 0 : -1}
            data-backdrop={openMobile ? "" : undefined}
            onClick={() => setOpenMobile(false)}
            className={cn(
               "fixed inset-0 z-40 cursor-default bg-viewerblack/40 transition-opacity duration-150 motion-reduce:transition-none lg:hidden",
               openMobile ? "opacity-100" : "pointer-events-none opacity-0"
            )}
         />
         <aside
            ref={ref}
            tabIndex={-1}
            role={openMobile ? "dialog" : undefined}
            aria-modal={openMobile || undefined}
            aria-label={openMobile ? "Navigation" : undefined}
            className={cn(
               SIDEBAR_BASE,
               openMobile ? SIDEBAR_ENTER : SIDEBAR_LEAVE,
               !open && "lg:hidden",
               className
            )}
            {...props}
         >
            {children}
         </aside>
      </>
   );
}

function SidebarTrigger({
   className,
   onClick,
   ...props
}: React.ComponentProps<typeof Button>) {
   const { toggleSidebar, openMobile, isDesktop, open } = useSidebar();
   const expanded = isDesktop ? open : openMobile;

   return (
      <Button
         variant="ghost"
         size="icon"
         aria-expanded={expanded}
         aria-label={expanded ? "Hide the sidebar" : "Show the sidebar"}
         className={className}
         onClick={(event) => {
            onClick?.(event);
            toggleSidebar();
         }}
         {...props}
      >
         <MenuIcon className="lg:hidden" aria-hidden="true" />
         <PanelLeftIcon className="hidden lg:block" aria-hidden="true" />
      </Button>
   );
}

export { Sidebar, SidebarProvider, SidebarTrigger, useSidebar };
