import InlineAlert from "@/components/inline-alert";
import { loadNext } from "@/components/list-pagination";
import { useSwitchServer } from "@/lib/hooks/useSwitchServer";
import { useModalActions } from "@/lib/contexts/modal-context";
import useServers from "@/lib/hooks/queries/server/useServers";
import { auditPath, sharingPath } from "@/lib/server-paths";
import { useUserId } from "@/lib/stores/session-store";
import useIsDesktop from "@/lib/hooks/useIsDesktop";
import { Permission, ROLE_LABELS, hasPermission } from "@s3m/permissions";
import { type ServerInfo } from "@s3m/shared";
import { Button } from "@s3m/ui/components/button";
import {
   DropdownMenu,
   DropdownMenuContent,
   DropdownMenuGroup,
   DropdownMenuItem,
   DropdownMenuLabel,
   DropdownMenuSeparator,
   DropdownMenuSub,
   DropdownMenuSubContent,
   DropdownMenuSubTrigger,
   DropdownMenuTrigger,
} from "@s3m/ui/components/dropdown-menu";
import { Skeleton } from "@s3m/ui/components/skeleton";
import { FOCUS_RING } from "@s3m/ui/lib/classes";
import { cn } from "@s3m/ui/lib/utils";
import {
   ArrowRightLeft,
   Check,
   CircleAlert,
   ChevronsUpDown,
   CirclePlus,
   LogOut,
   PenLine,
   ScrollText,
   Trash2,
   Users,
} from "lucide-react";
import { useGlobalPermission } from "@/lib/hooks/useGlobalPermission";
import { useRouter } from "next/router";
import { useRef, useState } from "react";
import ServerLogo from "./server-logo";

const TRIGGER =
   "flex w-full cursor-pointer items-center gap-2.5 rounded-lg border border-viewerborder bg-viewerwhite text-left outline-none transition-colors duration-150 hover:bg-viewergray";

const ServerOption = ({
   server,
   isCurrent,
}: {
   server: ServerInfo;
   isCurrent: boolean;
}) => (
   <>
      <ServerLogo provider={server.provider} />
      <span className="flex min-w-0 flex-1 flex-col">
         <span
            title={server.name}
            className="min-w-0 flex-1 truncate text-viewerblack"
         >
            {server.name}
         </span>
         <span className="truncate text-xs text-viewerlighttext">
            {ROLE_LABELS[server.userRole]}
         </span>
      </span>
      {isCurrent && (
         <Check
            aria-hidden="true"
            className="size-4 shrink-0 text-viewerblue"
         />
      )}
   </>
);

const ServerActions = ({ server }: { server: ServerInfo }) => {
   const { open: openModal } = useModalActions();
   const router = useRouter();
   const canDelete = hasPermission(server.userRole, Permission.DELETE_SERVER);
   return (
      <>
         {server.canShare && (
            <DropdownMenuItem
               onSelect={() => router.push(sharingPath(server.id))}
            >
               <Users aria-hidden="true" />
               Sharing
            </DropdownMenuItem>
         )}
         {(server.audit.canView || server.audit.canManage) && (
            <DropdownMenuItem
               onSelect={() => router.push(auditPath(server.id))}
            >
               <ScrollText aria-hidden="true" />
               Audit log
            </DropdownMenuItem>
         )}
         {hasPermission(server.userRole, Permission.RENAME_SERVER) && (
            <DropdownMenuItem onSelect={() => openModal("rename", { server })}>
               <PenLine aria-hidden="true" />
               Rename
            </DropdownMenuItem>
         )}
         <DropdownMenuItem
            variant="destructive"
            onSelect={() => openModal("disconnect", { server })}
         >
            {canDelete ? (
               <Trash2 aria-hidden="true" />
            ) : (
               <LogOut aria-hidden="true" />
            )}
            {canDelete ? "Delete server" : "Leave server"}
         </DropdownMenuItem>
      </>
   );
};

const ServerSelect = ({ compact = false }: { compact?: boolean }) => {
   const { open: openModal } = useModalActions();
   const canConnect = useGlobalPermission("server.create");
   const {
      servers,
      currentServer,
      isLoading,
      serverError,
      serverListError,
      hasNextPage,
      isFetching,
      isFetchNextPageError,
      fetchNextPage,
      refetch,
      refetchCurrentServer,
      isFetchingCurrentServer,
   } = useServers();
   const switchServer = useSwitchServer();
   const userId = useUserId();
   const isDesktop = useIsDesktop();
   const [open, setOpen] = useState(false);
   const pointerType = useRef("");

   if (!userId || isLoading) {
      return (
         <Skeleton
            className={cn("rounded-lg", compact ? "h-9 w-28" : "h-12 w-full")}
         />
      );
   }

   if (
      serverError &&
      !currentServer &&
      !servers.length &&
      !hasNextPage &&
      !serverListError
   ) {
      return (
         <div
            role="alert"
            className={cn(
               "flex w-full min-w-0 items-center gap-2 rounded-lg border border-viewerborder py-1 pr-1",
               compact ? "h-9 pl-2" : "h-12 pl-3"
            )}
         >
            <CircleAlert
               aria-hidden="true"
               className="size-4 shrink-0 text-viewertextred"
            />
            <span className="flex min-w-0 flex-1 flex-col">
               <span className="truncate text-sm font-medium text-viewerblack">
                  Couldn&apos;t load server
               </span>
               <span
                  className={cn(
                     "truncate text-xs text-viewertext",
                     compact && "hidden"
                  )}
                  title={serverError.message}
               >
                  {serverError.message}
               </span>
            </span>
            <Button
               variant="outline"
               size="sm"
               className="shrink-0"
               loading={isFetchingCurrentServer}
               onClick={() => void refetchCurrentServer()}
            >
               Try again
            </Button>
         </div>
      );
   }

   if (!currentServer && !servers.length && !hasNextPage && !serverListError) {
      if (!canConnect)
         return (
            <p
               title="No servers are shared with you yet."
               className={cn(
                  "px-1 text-sm text-viewertext",
                  compact && "truncate"
               )}
            >
               {compact ? "No servers" : "No servers are shared with you yet."}
            </p>
         );
      return (
         <Button
            variant="outline"
            size={compact ? "sm" : "default"}
            className={compact ? undefined : "h-12 w-full"}
            onClick={() => openModal("connect", {})}
         >
            <CirclePlus aria-hidden="true" />
            Add server
         </Button>
      );
   }

   const switchTo = (server: ServerInfo) => {
      setOpen(false);
      if (server.id !== currentServer?.id) void switchServer(server.id);
   };

   return (
      <DropdownMenu open={open} onOpenChange={setOpen}>
         <DropdownMenuTrigger
            aria-label={
               currentServer
                  ? `Switch server, current: ${currentServer.name}`
                  : "Switch server"
            }
            title={currentServer?.name}
            className={cn(
               TRIGGER,
               FOCUS_RING,
               compact ? "h-9 px-2.5" : "h-12 px-3"
            )}
         >
            {currentServer && <ServerLogo provider={currentServer.provider} />}
            <span
               className={cn(
                  "flex min-w-0 flex-1 flex-col",
                  compact && "hidden sm:flex"
               )}
            >
               <span className="min-w-0 flex-1 truncate text-sm font-medium text-viewerblack">
                  {currentServer?.name ?? "Choose a server"}
               </span>
               {currentServer && !compact && (
                  <span className="truncate text-xs text-viewertext">
                     {ROLE_LABELS[currentServer.userRole]}
                  </span>
               )}
            </span>
            <ChevronsUpDown
               aria-hidden="true"
               className="size-4 shrink-0 text-viewerlighttext"
            />
         </DropdownMenuTrigger>
         <DropdownMenuContent
            align={compact ? "end" : "start"}
            className={cn(
               "min-w-64",
               !compact && "w-[var(--radix-dropdown-menu-trigger-width)]"
            )}
         >
            <DropdownMenuLabel>Servers</DropdownMenuLabel>
            {serverError && (
               <>
                  <InlineAlert variant="plain" className="px-2 py-1.5">
                     {serverError.message}
                  </InlineAlert>
                  <DropdownMenuItem
                     disabled={isFetchingCurrentServer}
                     onSelect={(event) => {
                        event.preventDefault();
                        void refetchCurrentServer();
                     }}
                  >
                     Try loading this server again
                  </DropdownMenuItem>
               </>
            )}
            <DropdownMenuGroup>
               {servers.map((server) => {
                  const isCurrent = server.id === currentServer?.id;
                  if (!isDesktop) {
                     return (
                        <DropdownMenuItem
                           key={server.id}
                           textValue={server.name}
                           aria-current={isCurrent ? "true" : undefined}
                           className={cn(isCurrent && "bg-viewergray")}
                           onSelect={() => switchTo(server)}
                        >
                           <ServerOption
                              server={server}
                              isCurrent={isCurrent}
                           />
                        </DropdownMenuItem>
                     );
                  }
                  return (
                     <DropdownMenuSub key={server.id}>
                        <DropdownMenuSubTrigger
                           textValue={server.name}
                           aria-current={isCurrent ? "true" : undefined}
                           className={cn(isCurrent && "bg-viewergray")}
                           onPointerDown={(event) => {
                              pointerType.current = event.pointerType;
                           }}
                           onClick={(event) => {
                              // touch has no hover to open the submenu, so a tap opens it and its first item switches
                              if (isCurrent || pointerType.current === "touch")
                                 return;
                              event.preventDefault();
                              switchTo(server);
                           }}
                           onKeyDown={(event) => {
                              if (isCurrent || event.key !== "Enter") return;
                              event.preventDefault();
                              switchTo(server);
                           }}
                        >
                           <ServerOption
                              server={server}
                              isCurrent={isCurrent}
                           />
                        </DropdownMenuSubTrigger>
                        <DropdownMenuSubContent>
                           {isCurrent ? (
                              <DropdownMenuLabel>
                                 Current server
                              </DropdownMenuLabel>
                           ) : (
                              <DropdownMenuItem
                                 onSelect={() => switchTo(server)}
                              >
                                 <ArrowRightLeft aria-hidden="true" />
                                 <span className="min-w-0 truncate">
                                    Switch to {server.name}
                                 </span>
                              </DropdownMenuItem>
                           )}
                           <DropdownMenuSeparator />
                           <ServerActions server={server} />
                        </DropdownMenuSubContent>
                     </DropdownMenuSub>
                  );
               })}
            </DropdownMenuGroup>
            {serverListError && (
               <InlineAlert variant="plain" className="px-2 py-1.5">
                  {serverListError.message}
               </InlineAlert>
            )}
            {(hasNextPage || serverListError) && (
               <DropdownMenuItem
                  disabled={isFetching}
                  onSelect={(event) => {
                     event.preventDefault();
                     void loadNext({
                        error: serverListError,
                        isFetchNextPageError,
                        fetchNextPage,
                        refetch,
                     });
                  }}
               >
                  {isFetching
                     ? "Loading servers…"
                     : serverListError
                       ? "Try again"
                       : "Load more servers"}
               </DropdownMenuItem>
            )}
            {!isDesktop && currentServer && (
               <>
                  <DropdownMenuSeparator />
                  <DropdownMenuLabel
                     title={currentServer.name}
                     className="truncate"
                  >
                     {currentServer.name}
                  </DropdownMenuLabel>
                  <ServerActions server={currentServer} />
               </>
            )}
            {canConnect && (
               <>
                  <DropdownMenuSeparator />
                  <DropdownMenuItem onSelect={() => openModal("connect", {})}>
                     <CirclePlus aria-hidden="true" />
                     Add server
                  </DropdownMenuItem>
               </>
            )}
         </DropdownMenuContent>
      </DropdownMenu>
   );
};

export default ServerSelect;
