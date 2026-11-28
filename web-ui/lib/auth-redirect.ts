import { SITE_PATHS } from "@s3m/shared";

const isSafeNextPath = (value: unknown): value is string =>
   typeof value === "string" &&
   value.startsWith("/") &&
   !value.startsWith("//") &&
   !value.startsWith("/\\") &&
   !/[\s\p{Cc}]/u.test(value);

// a signed-in visitor is sent on from these
const AUTH_SCREENS = new Set<string>([SITE_PATHS.login]);

const NOT_AFTER_LOGIN = AUTH_SCREENS;

const PUBLIC_PATHS = new Set<string>([...NOT_AFTER_LOGIN, "/404", "/_error"]);

// a `next` pointing back at an auth screen would loop the signed-in redirect.
const afterLoginPath = (next: string | string[] | undefined): string => {
   if (!isSafeNextPath(next)) return SITE_PATHS.dashboard;
   const { pathname } = new URL(next, "http://placeholder");
   return NOT_AFTER_LOGIN.has(pathname) ? SITE_PATHS.dashboard : next;
};

const loginPathFor = (asPath: string, reason?: string): string => {
   const url = new URL(asPath, "http://placeholder");
   const next = `${url.pathname}${url.search}`;
   const params = new URLSearchParams();
   if (next !== "/") params.set("next", next);
   if (reason) params.set("reason", reason);
   const query = params.toString();
   return query ? `${SITE_PATHS.login}?${query}` : SITE_PATHS.login;
};

export {
   afterLoginPath,
   AUTH_SCREENS,
   isSafeNextPath,
   loginPathFor,
   PUBLIC_PATHS,
};
