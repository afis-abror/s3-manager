import Wordmark from "@/components/Brand/wordmark";
import ServerManagement from "@/components/Layout/Sidebar/server-management";
import { useShortcut } from "@/lib/shortcuts";
import { SITE_PATHS } from "@s3m/shared";
import { Button } from "@s3m/ui/components/button";
import { Sidebar, useSidebar } from "@s3m/ui/components/sidebar";
import { X } from "lucide-react";
import Link from "next/link";
import { useRouter } from "next/router";
import { useEffect } from "react";
import SidebarFooter from "./Sidebar/footer";

const ViewerSidebar = () => {
   const { events } = useRouter();
   const { setOpenMobile, toggleSidebar } = useSidebar();

   useEffect(() => {
      const close = () => setOpenMobile(false);
      events.on("routeChangeComplete", close);
      return () => events.off("routeChangeComplete", close);
   }, [events, setOpenMobile]);

   useShortcut({
      keys: "mod b",
      label: "Toggle sidebar",
      group: "Navigation",
      handler: toggleSidebar,
   });

   return (
      <Sidebar className="select-none">
         <div className="flex min-h-16 shrink-0 items-center justify-between border-b border-viewerborder bg-viewerwhite px-4 pt-[env(safe-area-inset-top)] lg:hidden">
            <Link
               href={SITE_PATHS.dashboard}
               className="flex shrink-0 items-center"
               draggable={false}
            >
               <Wordmark className="text-base" />
            </Link>
            <Button
               variant="ghost"
               size="icon"
               aria-label="Close menu"
               onClick={() => setOpenMobile(false)}
            >
               <X aria-hidden="true" />
            </Button>
         </div>
         <div className="flex min-h-0 flex-1 flex-col gap-6 px-4 py-5 pb-[max(1.25rem,env(safe-area-inset-bottom))]">
            <ServerManagement />
            <SidebarFooter />
         </div>
      </Sidebar>
   );
};

export { ViewerSidebar };
