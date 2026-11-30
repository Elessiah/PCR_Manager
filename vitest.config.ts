import { defineConfig } from 'vitest/config'
import react from '@vitejs/plugin-react'

// Standalone vitest config with jsdom environment for frontend testing
export default defineConfig({
  plugins: [react()],
  test: {
    environment: 'jsdom',
    globals: true,
    setupFiles: ['./src/test/setup.ts'],
    // Les tests de formulaires simulent la frappe au clavier : 5 s par défaut est trop
    // juste sur un runner CI partagé (échecs intermittents sans rapport avec le code).
    testTimeout: 15_000,
    css: false,
    include: ['src/**/*.{test,spec}.{ts,tsx}'],
    exclude: ['node_modules', 'dist', '.claude', '.git'],
    coverage: {
      provider: 'v8',
      reporter: ['text', 'html'],
      // Garde-fou anti-régression : juste sous la couverture actuelle (déc. 2026 :
      // lignes 67 %, branches 86 %, fonctions 78 %). À relever quand elle progresse.
      thresholds: {
        lines: 65,
        statements: 65,
        branches: 84,
        functions: 75,
      },
    },
  },
})
