import js from '@eslint/js';
import globals from 'globals';

export default [
  { ignores: ['src-tauri/target/', 'src-tauri/gen/', 'node_modules/'] },
  js.configs.recommended,
  {
    files: ['dist/**/*.js'],
    languageOptions: { sourceType: 'module', globals: globals.browser },
  },
  {
    files: ['test/**/*.js', 'test/**/*.mjs', 'tools/**/*.mjs', 'eslint.config.js', 'playwright.config.mjs'],
    languageOptions: { sourceType: 'module', globals: globals.node },
  },
  {
    // UI tests: code passed to page.evaluate runs in the browser
    files: ['test/ui/**/*.mjs'],
    languageOptions: { globals: { ...globals.node, ...globals.browser } },
  },
  {
    rules: {
      'no-unused-vars': ['error', { caughtErrors: 'none' }],
      'no-empty': ['error', { allowEmptyCatch: true }],
      eqeqeq: ['error', 'smart'],
      'no-var': 'error',
      'prefer-const': 'error',
      'no-implicit-globals': 'error',
      'no-shadow': 'off',
    },
  },
];
