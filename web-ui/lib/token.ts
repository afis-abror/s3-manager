// the bearer token lives in localStorage; the API re-checks the session on every request.
const TOKEN_KEY = "s3m.token";

const getToken = (): string | null => {
   if (typeof window === "undefined") return null;
   try {
      return window.localStorage.getItem(TOKEN_KEY);
   } catch {
      return null;
   }
};

const setToken = (token: string): void => {
   window.localStorage.setItem(TOKEN_KEY, token);
};

const clearToken = (): void => {
   try {
      window.localStorage.removeItem(TOKEN_KEY);
   } catch {
      // storage can be unavailable (private mode); nothing to clear then.
   }
};

export { TOKEN_KEY, clearToken, getToken, setToken };
