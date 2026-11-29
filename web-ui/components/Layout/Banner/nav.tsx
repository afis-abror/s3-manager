import { SITE_PATHS } from "@s3m/shared";
import { FOCUS_RING } from "@s3m/ui/lib/classes";
import { cn } from "@s3m/ui/lib/utils";
import { LayoutDashboard, Settings, type LucideIcon } from "lucide-react";
import Link from "next/link";
import { useRouter } from "next/router";

type NavItem = {
   href: string;
   label: string;
   icon: LucideIcon;
   match?: string;
};

const ITEM =
   "relative flex h-9 shrink-0 items-center gap-2 rounded-lg px-2.5 text-sm text-viewertext outline-none transition-colors duration-150 hover:bg-viewerborder/40 hover:text-viewerblack pointer-coarse:h-11";

const ACTIVE =
   "bg-viewerblue/10 font-medium text-viewerblack hover:bg-viewerblue/10";

const ITEMS: NavItem[] = [
   { href: SITE_PATHS.dashboard, label: "Dashboard", icon: LayoutDashboard },
   {
      href: SITE_PATHS.settingsProfile,
      label: "Settings",
      icon: Settings,
      match: "/settings",
   },
];

const isActive = (pathname: string, item: NavItem) => {
   const prefix = item.match ?? item.href;
   return pathname === prefix || pathname.startsWith(`${prefix}/`);
};

const HeaderNav = () => {
   const { pathname } = useRouter();

   return (
      <nav aria-label="Main" className="flex min-w-0 items-center gap-1">
         {ITEMS.map((item) => {
            const active = isActive(pathname, item);
            const Icon = item.icon;
            return (
               <Link
                  key={item.href}
                  href={item.href}
                  title={item.label}
                  aria-current={active ? "page" : undefined}
                  className={cn(ITEM, FOCUS_RING, active && ACTIVE)}
               >
                  <Icon
                     aria-hidden="true"
                     className={cn(
                        "size-4 shrink-0",
                        active ? "text-viewerblue" : "text-viewertext"
                     )}
                  />
                  <span className="hidden truncate md:inline">
                     {item.label}
                  </span>
                  <span className="sr-only md:hidden">{item.label}</span>
               </Link>
            );
         })}
      </nav>
   );
};

export default HeaderNav;
