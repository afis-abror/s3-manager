// the API and the UI share an origin in production; NEXT_PUBLIC_API_URL points
// the dev server (or a split deployment) at another one.
const apiOrigin = (process.env.NEXT_PUBLIC_API_URL ?? "").replace(/\/+$/, "");

const publicEnv = {
   apiOrigin,
   get siteOrigin(): string {
      return typeof window === "undefined" ? "" : window.location.origin;
   },
   hasLanding: false,
};

export { publicEnv };
