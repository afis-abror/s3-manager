import { useEffect, useState } from "react";

const DESKTOP_QUERY = "(min-width: 64rem)";

const useIsDesktop = () => {
   const [isDesktop, setIsDesktop] = useState(false);

   useEffect(() => {
      const query = window.matchMedia(DESKTOP_QUERY);
      const update = () => setIsDesktop(query.matches);
      update();
      query.addEventListener("change", update);
      return () => query.removeEventListener("change", update);
   }, []);

   return isDesktop;
};

export default useIsDesktop;
