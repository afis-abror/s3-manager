import SessionsAdmin from "@/components/Admin/sessions";
import { SettingsLayout } from "@/components/Layout";
import Seo from "@/components/seo";
import SettingsShell from "@/components/Settings/shell";
import type { NextPageWithLayout } from "@/pages/_app";

const Page: NextPageWithLayout = () => (
   <>
      <Seo title="All sessions" description="Instance administration." />
      <SettingsShell>
         <SessionsAdmin />
      </SettingsShell>
   </>
);

Page.getLayout = (page) => <SettingsLayout>{page}</SettingsLayout>;

export default Page;
