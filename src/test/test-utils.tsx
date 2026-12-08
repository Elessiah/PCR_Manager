import React from 'react'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { MemoryRouter, Routes, Route } from 'react-router'
import { render, RenderOptions } from '@testing-library/react'
import { AuthProvider } from '../context/AuthContext'
import { EtablissementActifFixe } from '../context/EtablissementActifContext'

const createTestQueryClient = () =>
  new QueryClient({
    defaultOptions: {
      queries: {
        retry: false,
        gcTime: 0,
      },
    },
  })

interface RenderWithProvidersOptions extends Omit<RenderOptions, 'wrapper'> {
  route?: string
  /**
   * Route pattern to mount the UI at, with optional URL params (e.g. '/travailleurs/:id').
   * Defaults to '*' so any `route` is matched and `useParams` works for paramaterised paths.
   */
  path?: string
  /** Établissement actif (lot T) ; 1 par défaut. */
  etablissementId?: number
}

const renderWithProviders = (
  ui: React.ReactElement,
  { route = '/', path = '*', etablissementId = 1, ...renderOptions }: RenderWithProvidersOptions = {}
) => {
  const testQueryClient = createTestQueryClient()

  // Auto-derive a sensible route pattern when the caller passes e.g. '/travailleurs/1'
  // so that useParams() resolves the id segment.
  // La requête (« ?onglet=controles ») ne fait pas partie du motif de route.
  const pathname = route.split(/[?#]/)[0]
  const resolvedPath =
    path === '*' && /\/\d+(?:\/|$)/.test(pathname)
      ? pathname.replace(/\/\d+(?=\/|$)/g, '/:id')
      : path

  const Wrapper = ({ children }: { children: React.ReactNode }) => (
    <QueryClientProvider client={testQueryClient}>
      <AuthProvider>
        <EtablissementActifFixe etablissementId={etablissementId}>
          <MemoryRouter initialEntries={[route]}>
            <Routes>
              <Route path={resolvedPath} element={children} />
            </Routes>
          </MemoryRouter>
        </EtablissementActifFixe>
      </AuthProvider>
    </QueryClientProvider>
  )

  return render(ui, { wrapper: Wrapper, ...renderOptions })
}

export * from '@testing-library/react'
export { renderWithProviders }
