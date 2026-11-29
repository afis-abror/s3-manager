import { Folder, Server } from "lucide-react";

type Row = {
   path: string;
   role: "Manager" | "Editor" | "Viewer";
   // folder-limited access is what sets this app apart, so it carries the accent
   limited?: boolean;
};

const ROWS: readonly Row[] = [
   { path: "brand-assets/", role: "Editor" },
   { path: "backups/", role: "Viewer" },
   { path: "clients/acme/", role: "Editor", limited: true },
];

const RoleChip = ({ role }: { role: Row["role"] }) => (
   <span className="rounded-md bg-viewergray px-2 py-0.5 text-xs font-medium text-viewertext">
      {role}
   </span>
);

// drawn from the app's own browse table so the panel shows the product, not a mood
const AccessPreview = () => (
   <figure className="flex flex-col gap-3">
      <div className="overflow-hidden rounded-xl bg-viewerwhite shadow-[0_24px_48px_-24px_rgba(8,15,40,0.6)]">
         <div className="flex items-center gap-2.5 border-b border-viewerborder px-4 py-3">
            <Server aria-hidden="true" className="size-4 text-viewertext" />
            <span className="text-sm font-medium text-viewerblack">
               Media storage
            </span>
            <span className="ml-auto text-xs text-viewertext">
               shared with your role
            </span>
         </div>
         <ul className="divide-y divide-viewerborder">
            {ROWS.map((row) => (
               <li
                  key={row.path}
                  className="flex items-center gap-3 px-4 py-3 text-sm"
               >
                  <Folder
                     aria-hidden="true"
                     className="size-4 shrink-0 text-viewerblue"
                  />
                  <span className="min-w-0 truncate font-mono text-[13px] text-viewerblack">
                     {row.path}
                  </span>
                  {row.limited && (
                     <span className="rounded-md bg-vieweraccent px-2 py-0.5 text-xs font-medium text-viewerblack">
                        this folder only
                     </span>
                  )}
                  <span className="ml-auto">
                     <RoleChip role={row.role} />
                  </span>
               </li>
            ))}
         </ul>
      </div>
      <figcaption className="text-xs text-viewerpaleblue">
         Example of a shared server, as it appears after you log in.
      </figcaption>
   </figure>
);

const AccessPanel = () => (
   <aside
      aria-label="About S3 Manager"
      className="hidden flex-1 flex-col justify-center gap-10 bg-viewerdarkblue px-12 py-16 lg:flex xl:px-20"
   >
      <div className="flex max-w-md flex-col gap-4">
         <h2 className="text-balance text-3xl font-semibold leading-tight tracking-tight text-viewerwhite">
            Your team&apos;s S3 buckets, each person seeing{" "}
            <span className="text-vieweraccent">exactly their folders.</span>
         </h2>
         <p className="text-pretty text-base leading-relaxed text-viewerpaleblue">
            Your administrator creates your account. Whoever connects a server
            decides which buckets and folders you can open. The people they
            share with never see the storage keys.
         </p>
      </div>
      <div className="max-w-md">
         <AccessPreview />
      </div>
   </aside>
);

export default AccessPanel;
