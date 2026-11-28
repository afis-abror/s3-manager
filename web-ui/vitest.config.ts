import { defineConfig } from "vitest/config";

const here = import.meta.dirname;

export default defineConfig({
   resolve: {
      alias: [
         { find: /^@\//, replacement: `${here}/` },
         {
            find: /^@s3m\/shared$/,
            replacement: `${here}/packages/shared/index.ts`,
         },
         {
            find: /^@s3m\/shared\/(.*)$/,
            replacement: `${here}/packages/shared/$1.ts`,
         },
         {
            find: /^@s3m\/permissions$/,
            replacement: `${here}/packages/permissions/index.ts`,
         },
         {
            find: /^@s3m\/ui\/lib\/(.*)$/,
            replacement: `${here}/packages/ui/lib/$1.ts`,
         },
         {
            find: /^@s3m\/ui\/components\/(.*)$/,
            replacement: `${here}/packages/ui/components/$1.tsx`,
         },
         {
            find: /^@s3m\/ui\/(error-boundary|error-page)$/,
            replacement: `${here}/packages/ui/$1.tsx`,
         },
      ],
   },
   test: {
      include: ["**/*.test.ts"],
      exclude: ["**/node_modules/**", "**/.next/**", "out/**"],
      setupFiles: ["./lib/test/setup.ts"],
   },
});
