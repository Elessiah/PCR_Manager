// Page « Historique » (lot R) : historique des contrôles de tous les appareils, en lecture seule.
// Les saisies et corrections se font dans la fiche de l'appareil (onglet « Historique »).
import { useSearchParams } from 'react-router';
import { PageHead } from '../../components/ui/PageHead';
import HistoriqueControles from './HistoriqueControles';

/** `?ouvrir=ID` (lien depuis la fiche) : section de cet appareil ouverte au chargement. */
export function appareilAOuvrir(v: string | null): number | null {
  if (!v || !/^[1-9][0-9]{0,15}$/.test(v)) return null;
  const n = Number(v);
  return Number.isSafeInteger(n) ? n : null;
}

export default function HistoriquePage() {
  const [searchParams] = useSearchParams();
  const ouvrir = appareilAOuvrir(searchParams.get('ouvrir'));
  return (
    <div className="espace-y-4">
      <PageHead
        title="Historique"
        sub="Contrôles qualité, vérifications techniques et maintenances de tous les appareils, avec leurs rapports PDF. Les prochaines échéances sont dans la fiche de chaque appareil et dans « Actions »."
      />
      <HistoriqueControles key={ouvrir ?? 'tous'} ouvrirInitial={ouvrir} />
    </div>
  );
}
