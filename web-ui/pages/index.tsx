import { SITE_PATHS } from "@s3m/shared";
import { useRouter } from "next/router";
import { useEffect } from "react";

// the static export has no server redirects, so the home page forwards in the browser.
const IndexPage = () => {
   const router = useRouter();
   useEffect(() => {
      void router.replace(SITE_PATHS.dashboard);
   }, [router]);
   return null;
};

export default IndexPage;
