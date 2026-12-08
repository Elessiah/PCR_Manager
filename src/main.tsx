import React from 'react'
import ReactDOM from 'react-dom/client'
import { BrowserRouter } from 'react-router'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import App from './App'
import { AuthProvider } from './context/AuthContext'
import { Toaster } from 'sonner'
import './fonts.css'
import './index.css'
import { installerPolyfillGapFlex, navigateurGereGapFlex } from './lib/flexGapPolyfill'
import { installerGardeFocusModale } from './lib/modalFocusGuard'

// WebKit des Mac anciens (macOS Catalina, Safari 13.1) : `gap` ignoré sur les conteneurs flex.
if (!navigateurGereGapFlex()) installerPolyfillGapFlex()

// Tab reste dans la fenêtre modale ouverte (toutes les fenêtres `role="dialog"` + `aria-modal`).
installerGardeFocusModale()

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      staleTime: 30_000,
      refetchOnWindowFocus: true,
    },
  },
})

function Root() {
  return (
    <QueryClientProvider client={queryClient}>
      <BrowserRouter>
        <AuthProvider>
          <App />
          <Toaster position="bottom-right" richColors />
        </AuthProvider>
      </BrowserRouter>
    </QueryClientProvider>
  )
}

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <Root />
  </React.StrictMode>,
)
