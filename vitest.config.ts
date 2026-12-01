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
      // Vitest 4+ n'a plus `coverage.all` : sans `include`, les fichiers qu'aucun test
      // n'importe disparaîtraient du rapport au lieu de compter pour 0 %.
      include: ['src/**/*.{ts,tsx}'],
      exclude: ['src/**/*.{test,spec}.{ts,tsx}', 'src/test/**', 'src/**/*.d.ts'],
      // Garde-fou anti-régression : juste sous la couverture actuelle (déc. 2026, mesure
      // Vitest 5 — le remappage v8 par AST compte autrement que Vitest 1 : lignes 89 %,
      // instructions 87,6 %, branches 84,2 %, fonctions 87,6 %). À relever quand elle progresse.
      thresholds: {
        lines: 87,
        statements: 86,
        branches: 83,
        functions: 85,
      },
    },
  },
})
