// the bearer token lives in sessionStorage (per tab, gone when the tab
// closes); the API re-checks the session on every request. Legacy copies in
// localStorage move over on first read.
const TOKEN_KEY = "s3m.token";
const LEGACY_KEY = "s3m.token";

const getToken = (): string | null => {
   if (typeof window === "undefined") return null;
   try {
      const token = window.sessionStorage.getItem(TOKEN_KEY);
      if (token !== null) return token;
      // one-time migration from the old localStorage location
      const legacy = window.localStorage.getItem(LEGACY_KEY);
      if (legacy !== null) {
         window.sessionStorage.setItem(TOKEN_KEY, legacy);
         window.localStorage.removeItem(LEGACY_KEY);
      }
      return legacy;
   } catch {
      return null;
   }
};

const setToken = (token: string): void => {
   window.sessionStorage.setItem(TOKEN_KEY, token);
};

const clearToken = (): void => {
   try {
      window.sessionStorage.removeItem(TOKEN_KEY);
      window.localStorage.removeItem(LEGACY_KEY);
   } catch {
      // storage can be unavailable (private mode); nothing to clear then.
   }
};

export { TOKEN_KEY, clearToken, getToken, setToken };
