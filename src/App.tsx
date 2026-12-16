import { useEffect, useRef } from 'react';
import { Routes, Route, Navigate } from 'react-router';
import { useAuth } from './context/AuthContext';
import AppShell from './components/layout/AppShell';
import Dashboard from './modules/dashboard/Dashboard';
import Etablissement from './modules/etablissement/Etablissement';
import TravailleursList from './modules/travailleurs/TravailleursList';
import TravailleurFiche from './modules/travailleurs/TravailleurFiche';
import AppareilsList from './modules/appareils/AppareilsList';
import AppareilFiche from './modules/appareils/AppareilFiche';
import Actions from './modules/actions/Actions';
import HistoriquePage from './modules/historique/HistoriquePage';
import EvaluationsPage from './modules/evaluations/EvaluationsPage';
import EvaluationForm from './modules/evaluations/EvaluationForm';
import LoginPage from './modules/auth/LoginPage';
import TotpSetupPage from './modules/auth/TotpSetupPage';
import StartupScreen from './components/StartupScreen';
import EcranVerrouillage from './modules/auth/EcranVerrouillage';
import ParametresPage from './modules/parametres/ParametresPage';

function RequireAuth({ children }: { children: React.ReactNode }) {
  const { isAuthenticated, isAuthLoading, isLocked } = useAuth();
  if (isAuthLoading) return null;
  // Verrouillée : pas de redirection, la page reste montée derrière l'écran de verrouillage.
  if (!isAuthenticated && !isLocked) return <Navigate to="/login" replace />;
  return <>{children}</>;
}

/**
 * Verrouillage (lot W2) : toute l'application reste montée (même arbre, rien n'est démonté) mais
 * cachée et inerte derrière l'écran de verrouillage, quelle que soit la page (configuration du
 * code TOTP comprise), pour retrouver une saisie en cours (gardée en mémoire seulement) après la
 * reconnexion.
 */
export function ZoneVerrouillable({ children }: { children: React.ReactNode }) {
  const { isLocked } = useAuth();
  const contenuRef = useRef<HTMLDivElement>(null);
  // `inert` posé par le DOM (le code date de React 18, qui ne le typait pas) : rien de cliquable
  // ni de focalisable derrière l'écran.
  useEffect(() => {
    const el = contenuRef.current;
    if (!el) return;
    if (isLocked) el.setAttribute('inert', '');
    else el.removeAttribute('inert');
  }, [isLocked]);
  return (
    <>
      <div
        ref={contenuRef}
        data-testid="contenu-application"
        aria-hidden={isLocked ? true : undefined}
        style={isLocked ? { display: 'none' } : undefined}
      >
        {children}
      </div>
      {isLocked && <EcranVerrouillage />}
    </>
  );
}

function App() {
  const { isAuthLoading, startupError } = useAuth();
  // Tant que la base n'est pas prête, aucune page (connexion comprise) ne doit appeler le backend.
  if (isAuthLoading || startupError) return <StartupScreen />;

  return (
    <ZoneVerrouillable>
    <Routes>
      <Route path="/login" element={<LoginPage />} />
      <Route path="/totp-setup" element={<TotpSetupPage />} />
      <Route
        element={
          <RequireAuth>
            <AppShell />
          </RequireAuth>
        }
      >
        <Route index element={<Dashboard />} />
        <Route path="etablissement" element={<Etablissement />} />
        <Route path="travailleurs" element={<TravailleursList />} />
        <Route path="travailleurs/:id" element={<TravailleurFiche />} />
        <Route path="appareils" element={<AppareilsList />} />
        <Route path="appareils/:id" element={<AppareilFiche />} />
        <Route path="evaluations" element={<EvaluationsPage />} />
        {/* Ancienne adresse de la page des évaluations (page « Compétences » retirée au lot G). */}
        <Route path="competences" element={<Navigate to="/evaluations" replace />} />
        <Route path="evaluations/nouvelle" element={<EvaluationForm />} />
        <Route path="evaluations/:id/modifier" element={<EvaluationForm />} />
        <Route path="actions" element={<Actions />} />
        <Route path="historique" element={<HistoriquePage />} />
        <Route path="parametres" element={<ParametresPage />} />
      </Route>
    </Routes>
    </ZoneVerrouillable>
  );
}

export default App;
