import { useNavigate } from 'react-router';
import { useEtablissementActif } from '../../context/EtablissementActifContext';
import { Button } from './Button';
import { Card, CardBody } from './Card';

/**
 * Fiche d'un autre établissement que l'établissement actif (lien gardé, adresse saisie) : rien
 * n'en est affiché ; l'utilisateur peut passer sur son établissement ou revenir à la liste
 * (lot T, jamais de mélange entre établissements).
 */
export default function FicheAutreEtablissement({ etablissementId, retour, libelleRetour }: {
  etablissementId: number;
  retour: string;
  libelleRetour: string;
}) {
  const { etablissements, choisir } = useEtablissementActif();
  const navigate = useNavigate();
  const proprietaire = etablissements.find((e) => e.id === etablissementId);
  return (
    <Card data-testid="fiche-autre-etablissement">
      <CardBody className="espace-y-3">
        <p className="text-[14px] text-text">
          Cette fiche appartient à un autre établissement
          {proprietaire ? ` (« ${proprietaire.denomination.trim() || 'Établissement sans nom'} »)` : ''}.
        </p>
        <div className="flex flex-wrap">
          {proprietaire && (
            <Button type="button" variant="primary" className="mr-2 mb-1" onClick={() => choisir(proprietaire.id)}>
              Passer sur cet établissement
            </Button>
          )}
          <Button type="button" variant="ghost" className="mb-1" onClick={() => navigate(retour)}>
            {libelleRetour}
          </Button>
        </div>
      </CardBody>
    </Card>
  );
}
