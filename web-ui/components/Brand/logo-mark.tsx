import { cn } from "@s3m/ui/lib/utils";

// a bucket with a rim band: the thing every screen of the app is about.
// public/favicon.svg draws the same shape; keep the two in sync.
const LogoMark = ({ className }: { className?: string }) => (
   <svg
      viewBox="0 0 32 32"
      aria-hidden="true"
      className={cn("size-7 shrink-0", className)}
   >
      <rect width="32" height="32" rx="8" fill="#3658c1" />
      <path
         d="M8 9h16l-1.8 13.4a2.2 2.2 0 0 1-2.2 1.9h-8a2.2 2.2 0 0 1-2.2-1.9L8 9Z"
         fill="#fff"
      />
      <path d="M8.6 13.6h14.8" stroke="#3658c1" strokeWidth="2.2" />
   </svg>
);

export default LogoMark;
