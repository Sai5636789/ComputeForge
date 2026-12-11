// ESLint flat config (Next.js 15, App Router, TypeScript).
// Added during the final integration audit: `next lint` prompted for interactive setup
// because no config existed, so CI could never run lint. `npm run lint`
// now runs `eslint .` directly.
//
// eslint-config-next 15.5.29 still ships the legacy eslintrc-style
// configs, so the flat config wraps them with FlatCompat (the standard
// migration path for this version pair: eslint 9.18 + eslint-config-next
// 15.5.29). Do not "simplify" this to the `eslint-config-next/...`
// flat imports — those entry points do not exist in this version.
import { FlatCompat } from "@eslint/eslintrc";
import path from "node:path";
import { fileURLToPath } from "node:url";

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const compat = new FlatCompat({ baseDirectory: __dirname });

const eslintConfig = [
  ...compat.extends("next/core-web-vitals", "next/typescript"),
  {
    ignores: ["node_modules/**", ".next/**", "out/**", "next-env.d.ts"],
  },
];

export default eslintConfig;
