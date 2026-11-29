import SectionLabel from "@/components/section-label";
import { useGlobalPermission } from "@/lib/hooks/useGlobalPermission";
import { SITE_PATHS } from "@s3m/shared";
import { FOCUS_RING } from "@s3m/ui/lib/classes";
import { cn } from "@s3m/ui/lib/utils";
import {
   LayoutDashboard,
   MonitorSmartphone,
   Settings,
   ShieldCheck,
   Users,
   type LucideIcon,
} from "lucide-react";
import Link from "next/link";
import { useRouter } from "next/router";

type NavItem = {
   href: string;
   label: string;
   icon: LucideIcon;
   match?: string;
};

const ITEM =
   "relative flex h-9 shrink-0 items-center gap-2.5 rounded-lg px-2 text-sm text-viewertext outline-none transition-colors duration-150 hover:bg-viewerborder/40 hover:text-viewerblack pointer-coarse:h-11";

const ACTIVE =
   "bg-viewerblue/10 font-medium text-viewerblack hover:bg-viewerblue/10";

const isActive = (pathname: string, item: NavItem) => {
   const prefix = item.match ?? item.href;
   return pathname === prefix || pathname.startsWith(`${prefix}/`);
};

const SidebarNavItem = ({
   item,
   pathname,
}: {
   item: NavItem;
   pathname: string;
}) => {
   const active = isActive(pathname, item);
   const Icon = item.icon;

   return (
      <Link
         href={item.href}
         aria-current={active ? "page" : undefined}
         className={cn(ITEM, FOCUS_RING, active && ACTIVE)}
      >
         {active && (
            <span
               aria-hidden="true"
               className="absolute top-1/2 left-0 h-4 w-0.5 -translate-y-1/2 rounded-full bg-viewerblue"
            />
         )}
         <Icon
            aria-hidden="true"
            className={cn(
               "size-4 shrink-0",
               active ? "text-viewerblue" : "text-viewertext"
            )}
         />
         <span className="min-w-0 truncate">{item.label}</span>
      </Link>
   );
};

const SidebarNav = () => {
   const { pathname } = useRouter();
   const canManageUsers = useGlobalPermission("user.manage");
   const canManageRoles = useGlobalPermission("role.manage");
   const canViewSessions = useGlobalPermission("session.manage_all");

   const primary: NavItem[] = [
      { href: SITE_PATHS.dashboard, label: "Dashboard", icon: LayoutDashboard },
      {
         href: SITE_PATHS.settingsProfile,
         label: "Settings",
         icon: Settings,
         match: "/settings",
      },
   ];

   const admin: NavItem[] = [];
   if (canManageUsers)
      admin.push({
         href: SITE_PATHS.adminUsers,
         label: "Users",
         icon: Users,
      });
   if (canManageRoles)
      admin.push({
         href: SITE_PATHS.adminRoles,
         label: "Roles",
         icon: ShieldCheck,
      });
   if (canViewSessions)
      admin.push({
         href: SITE_PATHS.adminSessions,
         label: "All sessions",
         icon: MonitorSmartphone,
      });

   return (
      <nav aria-label="Main" className="flex shrink-0 flex-col gap-4">
         <div className="flex flex-col gap-1">
            {primary.map((item) => (
               <SidebarNavItem
                  key={item.href}
                  item={item}
                  pathname={pathname}
               />
            ))}
         </div>
         {admin.length > 0 && (
            <div className="flex flex-col gap-1">
               <SectionLabel as="span" className="px-2">
                  Admin
               </SectionLabel>
               {admin.map((item) => (
                  <SidebarNavItem
                     key={item.href}
                     item={item}
                     pathname={pathname}
                  />
               ))}
            </div>
         )}
      </nav>
   );
};

export { ITEM as SIDEBAR_ITEM };
export default SidebarNav;
