import CommandMenuTrigger from "@/components/CommandMenu/trigger";
import Wordmark from "@/components/Brand/wordmark";
import { SITE_PATHS } from "@s3m/shared";
import Link from "next/link";
import HeaderNav from "./nav";
import ProfileDropdown from "./profile-dropdown";
import ServerSelect from "./server-select";

const ViewerBanner = () => (
   <header className="flex h-16 w-full shrink-0 items-center justify-between gap-2 border-b border-viewerborder bg-viewerwhite px-3 sm:gap-4 sm:px-6">
      <div className="flex min-w-0 items-center gap-2 sm:gap-4">
         <Link
            href={SITE_PATHS.dashboard}
            className="flex shrink-0 items-center"
            draggable={false}
         >
            <Wordmark className="text-base sm:text-lg" />
         </Link>
         <HeaderNav />
      </div>
      <div className="flex shrink-0 items-center gap-2 sm:gap-3">
         <ServerSelect compact />
         <CommandMenuTrigger />
         <ProfileDropdown />
      </div>
   </header>
);

export default ViewerBanner;
