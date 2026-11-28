import { SettingsLayout } from "@/components/Layout";
import Seo from "@/components/seo";
import SettingsShell from "@/components/Settings/shell";
import SharingSettings from "@/components/Sharing";
import type { NextPageWithLayout } from "@/pages/_app";

const SharingPage: NextPageWithLayout = () => (
   <>
      <Seo title="Sharing" description="Choose who can open your servers." />
      <SettingsShell>
         <SharingSettings />
      </SettingsShell>
   </>
);

SharingPage.getLayout = (page) => <SettingsLayout>{page}</SettingsLayout>;

export default SharingPage;
