import Avatar from "@/components/avatar";
import { authClient, requestSignOut } from "@/lib/auth";
import { supportUrl } from "@/lib/site-config";
import { toastFailure } from "@/lib/utils/toast";
import { GITHUB_URL } from "@s3m/shared";
import {
   DropdownMenu,
   DropdownMenuContent,
   DropdownMenuItem,
   DropdownMenuSeparator,
   DropdownMenuTrigger,
} from "@s3m/ui/components/dropdown-menu";
import { FOCUS_RING } from "@s3m/ui/lib/classes";
import { Code2, LifeBuoy, LogOut } from "lucide-react";

const ProfileDropdown = () => {
   const { data: session } = authClient.useSession();
   const user = session?.user;

   if (!user) {
      return (
         <div
            aria-hidden="true"
            className="size-8 rounded-full bg-viewergray pointer-coarse:size-11"
         />
      );
   }

   return (
      <DropdownMenu>
         <DropdownMenuTrigger
            aria-label="Account menu"
            className={`flex size-8 shrink-0 cursor-pointer items-center justify-center rounded-full outline-none pointer-coarse:size-11 ${FOCUS_RING}`}
         >
            <Avatar name={user.name} />
         </DropdownMenuTrigger>
         <DropdownMenuContent align="end" className="min-w-[14rem]">
            <div className="flex flex-col px-2.5 py-2">
               <span className="truncate text-sm font-medium text-viewerblack">
                  {user.name}
               </span>
               <span className="truncate text-xs text-viewertext">
                  {user.email}
               </span>
            </div>
            <DropdownMenuSeparator />
            <DropdownMenuItem asChild>
               <a href={GITHUB_URL} target="_blank" rel="noreferrer">
                  <Code2 aria-hidden="true" />
                  View source
               </a>
            </DropdownMenuItem>
            <DropdownMenuItem asChild>
               <a href={supportUrl()} target="_blank" rel="noreferrer">
                  <LifeBuoy aria-hidden="true" />
                  Support
               </a>
            </DropdownMenuItem>
            <DropdownMenuSeparator />
            <DropdownMenuItem
               variant="destructive"
               onSelect={() => void requestSignOut().catch(toastFailure)}
            >
               <LogOut aria-hidden="true" />
               Sign out
            </DropdownMenuItem>
         </DropdownMenuContent>
      </DropdownMenu>
   );
};

export default ProfileDropdown;
