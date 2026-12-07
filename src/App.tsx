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

function RequireAuth({ children }: { children: React.ReactNode }) {
  const { isAuthenticated, isAuthLoading } = useAuth();
  if (isAuthLoading) return null;
  if (!isAuthenticated) return <Navigate to="/login" replace />;
  return <>{children}</>;
}

function App() {
  const { isAuthLoading, startupError } = useAuth();
  // Tant que la base n'est pas prête, aucune page (connexion comprise) ne doit appeler le backend.
  if (isAuthLoading || startupError) return <StartupScreen />;

  return (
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
      </Route>
    </Routes>
  );
}

export default App;
