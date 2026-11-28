const REASON_NOTICES: Readonly<Record<string, string>> = {
   expired: "Your session has ended. Log in again to continue.",
   password: "Password changed. Log in with your new password.",
};

const loginNotice = (query: { reason?: string | string[] }): string | null =>
   typeof query.reason === "string" &&
   Object.hasOwn(REASON_NOTICES, query.reason)
      ? (REASON_NOTICES[query.reason] ?? null)
      : null;

export { loginNotice };
