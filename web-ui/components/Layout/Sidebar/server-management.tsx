import SectionLabel from "@/components/section-label";
import { useModalActions } from "@/lib/contexts/modal-context";
import useBuckets from "@/lib/hooks/queries/s3/useBuckets";
import { useCanCreateBucket } from "@/lib/hooks/usePermission";
import { Button } from "@s3m/ui/components/button";
import { Plus } from "lucide-react";
import BucketList from "./Buckets";
import SidebarNav from "./nav";
import ServerSelect from "@/components/Layout/Sidebar/Servers/server-select";

const ServerManagement = () => {
   const { open } = useModalActions();
   const canCreateBucket = useCanCreateBucket();
   const { buckets } = useBuckets();

   return (
      <div className="flex min-h-0 flex-1 flex-col gap-6">
         <div className="flex shrink-0 flex-col gap-2">
            <SectionLabel as="span">Servers</SectionLabel>
            <ServerSelect />
         </div>
         <SidebarNav />
         <div className="flex min-h-0 flex-1 flex-col gap-2">
            <div className="flex h-8 shrink-0 items-center justify-between pointer-coarse:h-11">
               <div className="flex min-w-0 items-center gap-2">
                  <SectionLabel as="span">Buckets</SectionLabel>
                  {buckets.length > 0 && (
                     <span className="text-[11px] font-medium text-viewerlighttext tabular-nums">
                        {buckets.length}
                     </span>
                  )}
               </div>
               {canCreateBucket && (
                  <Button
                     variant="ghost"
                     size="icon-sm"
                     aria-label="Create bucket"
                     onClick={() => open("createBucket", {})}
                  >
                     <Plus aria-hidden="true" />
                  </Button>
               )}
            </div>
            <BucketList />
         </div>
      </div>
   );
};

export default ServerManagement;
