import UsersAdmin from "@/components/Admin/users";
import { SettingsLayout } from "@/components/Layout";
import Seo from "@/components/seo";
import SettingsShell from "@/components/Settings/shell";
import type { NextPageWithLayout } from "@/pages/_app";

const Page: NextPageWithLayout = () => (
   <>
      <Seo title="Users" description="Instance administration." />
      <SettingsShell>
         <UsersAdmin />
      </SettingsShell>
   </>
);

Page.getLayout = (page) => <SettingsLayout>{page}</SettingsLayout>;

export default Page;
