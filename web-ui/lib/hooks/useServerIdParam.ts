import { useRouter } from "next/router";

const useServerIdParam = (): string => {
   const { server } = useRouter().query;
   return typeof server === "string" ? server : "";
};

export { useServerIdParam };
