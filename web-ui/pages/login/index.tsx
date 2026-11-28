import LoginForm from "@/components/Auth/login-form";
import Seo from "@/components/seo";
import { PRODUCT_NAME } from "@s3m/shared";

const LoginPage = () => (
   <>
      <Seo title="Log in" description={`Log in to ${PRODUCT_NAME}.`} />
      <LoginForm />
   </>
);

export default LoginPage;
