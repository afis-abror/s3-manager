import { api } from "@/lib/api";
import { queryKeys } from "@/lib/query-keys";
import type { PublicConfig } from "@s3m/shared";
import { useQuery } from "@tanstack/react-query";

type ConfigQuery = {
   data?: PublicConfig;
   isPending: boolean;
   isPlaceholderData?: boolean;
};

type EncryptionState = "loading" | "error" | "insecure" | "ready";

const CONFIG_ERROR =
   "Couldn't load this instance's settings. Reload the page and try again.";

const INSECURE_CONTEXT_ERROR =
   "Credentials can only be encrypted over HTTPS. Open this app over https:// or on localhost to connect a server.";

const ENCRYPTION_ERROR = "Couldn't encrypt the credentials in this browser";

const RETRIES = 3;

const usePublicConfig = () =>
   useQuery({
      queryKey: queryKeys.instanceConfig,
      queryFn: () => api.get<PublicConfig>("/api/config"),
      staleTime: Infinity,
      gcTime: Infinity,
      retry: RETRIES,
      retryOnMount: true,
   });

const encryptionSupported = (): boolean =>
   typeof window === "undefined" ||
   (window.isSecureContext === true &&
      typeof window.crypto?.subtle?.encrypt === "function");

const encryptionState = ({
   data,
   isPending,
   isPlaceholderData,
}: ConfigQuery): EncryptionState => {
   if (!encryptionSupported()) return "insecure";
   if (isPlaceholderData) return "loading";
   return data?.encryptionPublicKey ? "ready" : isPending ? "loading" : "error";
};

const encryptionNotice = (state: EncryptionState): string | null =>
   state === "insecure"
      ? INSECURE_CONTEXT_ERROR
      : state === "error"
        ? CONFIG_ERROR
        : null;

export default usePublicConfig;
export { ENCRYPTION_ERROR, encryptionNotice, encryptionState };
export type { EncryptionState };
