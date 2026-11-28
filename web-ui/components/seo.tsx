import { PRODUCT_NAME } from "@s3m/shared";
import Head from "next/head";

type SeoProps = {
   title: string;
   description: string;
   canonical?: string;
   noindex?: boolean;
};

// an internal tool: every page stays out of search indexes.
const Seo = ({ title, description }: SeoProps) => {
   const fullTitle = title.includes(PRODUCT_NAME)
      ? title
      : `${title} | ${PRODUCT_NAME}`;
   return (
      <Head>
         <title>{fullTitle}</title>
         <meta name="description" content={description} />
         <meta name="robots" content="noindex, nofollow" />
      </Head>
   );
};

export default Seo;
