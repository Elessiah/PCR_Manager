import js from '@eslint/js'
import { defineConfig } from 'eslint/config'
import globals from 'globals'
import reactHooks from 'eslint-plugin-react-hooks'
import tseslint from 'typescript-eslint'

// Configuration « flat » (ESLint ≥ 9) équivalente à l'ancien .eslintrc.cjs :
// eslint:recommended + typescript-eslint recommended + règles des hooks React.
export default defineConfig(
  { ignores: ['dist'] },
  {
    files: ['**/*.{ts,tsx}'],
    extends: [js.configs.recommended, tseslint.configs.recommended],
    languageOptions: {
      ecmaVersion: 2020,
      globals: globals.browser,
    },
    plugins: { 'react-hooks': reactHooks },
    rules: {
      // Uniquement les deux règles historiques (preset « recommended » v4) ;
      // les règles React Compiler du preset v7 ne sont pas activées ici.
      'react-hooks/rules-of-hooks': 'error',
      'react-hooks/exhaustive-deps': 'warn',
    },
  },
)
