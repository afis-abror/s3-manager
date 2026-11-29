import { PRODUCT_NAME } from "@s3m/shared";
import { cn } from "@s3m/ui/lib/utils";
import LogoMark from "./logo-mark";

type WordmarkProps = { className?: string; tone?: "brand" | "light" };

const Wordmark = ({ className, tone = "brand" }: WordmarkProps) => (
   <span
      className={cn(
         "inline-flex select-none items-center gap-2 text-lg font-semibold tracking-tight",
         tone === "light" ? "text-viewerwhite" : "text-viewerblack",
         className
      )}
   >
      <LogoMark />
      {PRODUCT_NAME}
   </span>
);

export default Wordmark;
