import { defineConfig, globalIgnores } from "eslint/config";
import nextVitals from "eslint-config-next/core-web-vitals";
import nextTs from "eslint-config-next/typescript";

// ESLint 10: eslint-config-next bundles eslint-plugin-react 7.37, eslint-plugin-import 2.32 and
// eslint-plugin-jsx-a11y 6.10, whose peer ranges stop at ESLint 9. package.json's `overrides` point
// their eslint peer at ours; remove them once those plugins list ESLint 10. Every rule this config
// turns on runs on 10, but some others call APIs 10 removed and crash, so don't turn them on until
// then: react/jsx-equals-spacing, react/jsx-tag-spacing, react/jsx-curly-spacing,
// react/jsx-one-expression-per-line and import/order.

const eslintConfig = defineConfig([
  ...nextVitals,
  ...nextTs,
  // Override default ignores of eslint-config-next.
  globalIgnores([
    // Default ignores of eslint-config-next:
    ".next/**",
    "out/**",
    "build/**",
    "next-env.d.ts",
    // The desktop demo's built bundle.
    "public/demo/**",
  ]),
]);

export default eslintConfig;
