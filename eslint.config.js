// ESLint flat config. Run with `npm run lint`; part of `npm run check`.
// Type-aware typescript-eslint rules plus eslint-plugin-svelte. Formatting is
// Prettier's job, so eslint-config-prettier switches off every rule that would
// argue with it.
import js from "@eslint/js";
import prettier from "eslint-config-prettier";
import svelte from "eslint-plugin-svelte";
import globals from "globals";
import tseslint from "typescript-eslint";

export default tseslint.config(
  {
    ignores: [
      ".svelte-kit/**",
      "build/**",
      "node_modules/**",
      "src-tauri/**",
      "static/**",
      "demo/**",
      "docs/**",
    ],
  },
  js.configs.recommended,
  ...tseslint.configs.recommendedTypeChecked,
  ...svelte.configs.recommended,
  prettier,
  ...svelte.configs.prettier,
  {
    languageOptions: {
      globals: { ...globals.browser, ...globals.node },
      parserOptions: {
        projectService: true,
        tsconfigRootDir: import.meta.dirname,
        extraFileExtensions: [".svelte"],
      },
    },
    linterOptions: { reportUnusedDisableDirectives: "error" },
    rules: {
      "@typescript-eslint/no-unused-vars": [
        "error",
        { argsIgnorePattern: "^_", varsIgnorePattern: "^_", destructuredArrayIgnorePattern: "^_" },
      ],
      eqeqeq: ["error", "always", { null: "ignore" }],
      // An async function without await is harmless; a missing await at a call
      // site is what hurts, and no-floating-promises catches that.
      "@typescript-eslint/require-await": "off",
      // Flags every Map/Set in a .svelte.ts file, including private bookkeeping
      // fields that are non-reactive on purpose. SvelteMap there would fire
      // effects on every write.
      "svelte/prefer-svelte-reactivity": "off",
      // In a Tauri WebView, window.confirm/alert/prompt are async replacements
      // that return a Promise, while lib.dom types them as synchronous, so
      // `if (!confirm(...))` type-checks and never asks. Use the dialog plugin.
      "no-restricted-globals": [
        "error",
        {
          name: "confirm",
          message: "Use ask/confirm from @tauri-apps/plugin-dialog and await it.",
        },
        { name: "alert", message: "Use message from @tauri-apps/plugin-dialog and await it." },
        { name: "prompt", message: "Tauri has no prompt; build a dialog in the page." },
      ],
      "no-restricted-properties": [
        "error",
        { object: "window", property: "confirm", message: "Use @tauri-apps/plugin-dialog." },
        { object: "window", property: "alert", message: "Use @tauri-apps/plugin-dialog." },
        { object: "window", property: "prompt", message: "Tauri has no prompt." },
      ],
    },
  },
  {
    files: ["**/*.svelte", "**/*.svelte.ts", "**/*.svelte.js"],
    languageOptions: {
      parserOptions: { parser: tseslint.parser },
    },
  },
  {
    // typescript-eslint cannot resolve the prop types of a .svelte component
    // imported into another .svelte file, so callbacks passed as props read as
    // `any`. svelte-check types those props; these rules would only report the
    // parser's blind spot.
    // svelte-check --tsgo on TypeScript 7.1 blanks the ambient '*.svelte' module
    // in node_modules/svelte, so `typeof import("./X.svelte")` reads as `any` too.
    files: ["**/*.svelte"],
    rules: {
      "@typescript-eslint/no-redundant-type-constituents": "off",
      "@typescript-eslint/no-unsafe-assignment": "off",
      "@typescript-eslint/no-unsafe-member-access": "off",
      "@typescript-eslint/no-unsafe-call": "off",
      "@typescript-eslint/no-unsafe-return": "off",
      "@typescript-eslint/no-unsafe-argument": "off",
    },
  },
  {
    // Mocks and JSON fixtures are untyped by nature.
    files: ["**/*.test.ts", "**/*.test.js"],
    rules: {
      "@typescript-eslint/no-unsafe-assignment": "off",
      "@typescript-eslint/no-unsafe-member-access": "off",
      "@typescript-eslint/no-unsafe-call": "off",
      "@typescript-eslint/no-unsafe-return": "off",
      "@typescript-eslint/no-unsafe-argument": "off",
      "@typescript-eslint/no-explicit-any": "off",
    },
  },
  {
    // Plain JS tooling outside the tsconfig: lint without type information.
    files: ["**/*.{js,mjs,cjs}"],
    ...tseslint.configs.disableTypeChecked,
  },
);
