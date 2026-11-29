import js from "@eslint/js";
import pluginNext from "@next/eslint-plugin-next";
import eslintConfigPrettier from "eslint-config-prettier";
import pluginReact from "eslint-plugin-react";
import pluginReactHooks from "eslint-plugin-react-hooks";
import globals from "globals";
import tseslint from "typescript-eslint";

export default [
   {
      ignores: [
         "**/node_modules/**",
         "**/.next/**",
         "**/.next-dev/**",
         "out/**",
         "**/next-env.d.ts",
      ],
   },
   js.configs.recommended,
   ...tseslint.configs.recommended,
   pluginReact.configs.flat.recommended,
   {
      languageOptions: {
         ecmaVersion: "latest",
         sourceType: "module",
         globals: { ...globals.browser, ...globals.node },
      },
      plugins: { "react-hooks": pluginReactHooks, "@next/next": pluginNext },
      settings: { react: { version: "detect" } },
      rules: {
         ...pluginReactHooks.configs.recommended.rules,
         ...pluginNext.configs.recommended.rules,
         ...pluginNext.configs["core-web-vitals"].rules,
         "react/react-in-jsx-scope": "off",
         "react/prop-types": "off",
         "@typescript-eslint/no-unused-vars": [
            "error",
            { argsIgnorePattern: "^_", varsIgnorePattern: "^_" },
         ],
      },
   },
   eslintConfigPrettier,
];
