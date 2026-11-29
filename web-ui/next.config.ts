import type { NextConfig } from "next";

const isProduction = process.env.NODE_ENV === "production";
// the dev server proxies the API so the browser sees one origin, as in production
const API_DEV_ORIGIN = process.env.API_DEV_ORIGIN ?? "http://localhost:7790";

const nextConfig: NextConfig = {
   // production builds are static files the Rust server serves
   output: isProduction ? "export" : undefined,
   // dev gets its own build folder so a production build never breaks a running dev server
   distDir: isProduction ? ".next" : ".next-dev",
   reactStrictMode: true,
   poweredByHeader: false,
   images: { unoptimized: true },
   // hosts other than localhost that may load the dev server's assets
   allowedDevOrigins: (process.env.DEV_ORIGINS ?? "")
      .split(",")
      .map((host) => host.trim())
      .filter(Boolean),
   ...(isProduction
      ? {}
      : {
           rewrites: async () => [
              {
                 source: "/api/:path*",
                 destination: `${API_DEV_ORIGIN}/api/:path*`,
              },
              {
                 source: "/auth/:path*",
                 destination: `${API_DEV_ORIGIN}/auth/:path*`,
              },
           ],
        }),
};

export default nextConfig;
