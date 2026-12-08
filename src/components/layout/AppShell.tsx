import { Outlet } from 'react-router';
import Sidebar from './Sidebar';
import Topbar from './Topbar';
import FirstSetupModal from './FirstSetupModal';
import { EtablissementActifProvider, useEtablissementId } from '../../context/EtablissementActifContext';

/** Contenu de la page, remonté à chaque changement d'établissement (filtres, fenêtres et saisies
 *  en cours de l'établissement précédent oubliés). */
function Page() {
  const etablissementId = useEtablissementId();
  return (
    <div key={etablissementId} className="shrink-0 px-8 pt-7 pb-14 max-w-[1320px] mx-auto w-full">
      <Outlet />
    </div>
  );
}

function FirstSetup() {
  const etablissementId = useEtablissementId();
  return <FirstSetupModal key={etablissementId} />;
}

export default function AppShell() {
  return (
    <EtablissementActifProvider>
      <div className="grid grid-cols-[240px_1fr] grid-rows-[minmax(0,1fr)] h-screen bg-bg">
        <Sidebar />
        <main className="min-h-0 overflow-auto flex flex-col">
          <Topbar />
          <Page />
        </main>
        <FirstSetup />
      </div>
    </EtablissementActifProvider>
  );
}
