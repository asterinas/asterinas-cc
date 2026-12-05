import js from "@eslint/js";
import pluginVue from "eslint-plugin-vue";
import globals from "globals";
import tseslint from "typescript-eslint";

export default tseslint.config(
  { ignores: ["dist/**", "node_modules/**", "public/**"] },
  js.configs.recommended,
  ...tseslint.configs.recommended,
  // Only Vue's correctness rules: the formatting category conflicts with Prettier,
  // and running both would keep rewriting the same lines.
  ...pluginVue.configs["flat/essential"],
  {
    files: ["**/*.vue"],
    languageOptions: {
      parserOptions: {
        parser: tseslint.parser,
        extraFileExtensions: [".vue"],
      },
    },
  },
  {
    languageOptions: {
      globals: { ...globals.browser },
    },
  },
  {
    rules: {
      // View names follow the existing route naming (`Overview`, `SettingsView`, ...);
      // renaming them for the rule would churn the router and every test that mounts them.
      "vue/multi-word-component-names": "off",
      // `any` is load-bearing in FieldRenderer and outputIngress type narrowing;
      // converting it to `unknown` breaks vue-tsc, so it stays visible as a warning.
      "@typescript-eslint/no-explicit-any": "warn",
    },
  },
  {
    // These two editors take a config object prop and edit it in place. Switching them
    // to emit-based updates is a separate refactor with its own regression surface.
    files: ["src/components/EntryEditor.vue", "src/components/FieldRenderer.vue"],
    rules: { "vue/no-mutating-props": "off" },
  },
  {
    // The Vue SFC shim copies `DefineComponent<{}, {}, any>` from the Vue docs verbatim.
    files: ["**/*.d.ts"],
    rules: { "@typescript-eslint/no-empty-object-type": "off" },
  },
);
