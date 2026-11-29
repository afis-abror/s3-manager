import { supportUrl } from "@/lib/site-config";
import { useShortcutRegistry } from "@/lib/shortcuts";
import { Kbd } from "@s3m/ui/components/kbd";
import { FOCUS_RING } from "@s3m/ui/lib/classes";
import { cn } from "@s3m/ui/lib/utils";
import { Keyboard, LifeBuoy } from "lucide-react";
import { SIDEBAR_ITEM } from "./nav";

const SidebarFooter = () => {
   const { setHelpOpen } = useShortcutRegistry();

   return (
      <div className="mt-auto flex shrink-0 flex-col gap-1 border-t border-viewerborder pt-4">
         <button
            type="button"
            onClick={() => setHelpOpen(true)}
            className={cn(SIDEBAR_ITEM, FOCUS_RING, "w-full")}
         >
            <Keyboard
               aria-hidden="true"
               className="size-4 shrink-0 text-viewertext"
            />
            <span className="min-w-0 truncate">Keyboard shortcuts</span>
            <Kbd keys="?" className="ml-auto" />
         </button>
         <a
            href={supportUrl()}
            target="_blank"
            rel="noreferrer"
            className={cn(SIDEBAR_ITEM, FOCUS_RING)}
         >
            <LifeBuoy
               aria-hidden="true"
               className="size-4 shrink-0 text-viewertext"
            />
            <span className="min-w-0 truncate">Support</span>
         </a>
      </div>
   );
};

export default SidebarFooter;
