import { PRODUCT_NAME } from "@s3m/shared";
import { cn } from "@s3m/ui/lib/utils";

// a text wordmark stands in until the product has its own logo
const Wordmark = ({ className }: { className?: string }) => (
   <span
      className={cn(
         "select-none text-lg font-semibold tracking-tight text-viewerblue",
         className
      )}
   >
      {PRODUCT_NAME}
   </span>
);

export default Wordmark;
