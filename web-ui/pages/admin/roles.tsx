import RolesAdmin from "@/components/Admin/roles";
import { SettingsLayout } from "@/components/Layout";
import Seo from "@/components/seo";
import SettingsShell from "@/components/Settings/shell";
import type { NextPageWithLayout } from "@/pages/_app";

const Page: NextPageWithLayout = () => (
   <>
      <Seo title="Roles" description="Instance administration." />
      <SettingsShell>
         <RolesAdmin />
      </SettingsShell>
   </>
);

Page.getLayout = (page) => <SettingsLayout>{page}</SettingsLayout>;

export default Page;
