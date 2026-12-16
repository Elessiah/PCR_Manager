// Carte « Travailleurs affectés » de la fiche appareil (lot G) : chaque travailleur affecté avec
// « Formé le JJ/MM/AAAA » ou « À former », et la saisie groupée d'une formation (plusieurs
// travailleurs cochés, une seule date). Cocher un travailleur non affecté lui assigne l'appareil
// (décision de l'utilisateur).

import { useEffect, useId, useRef, useState, type KeyboardEvent } from 'react';
import { useNavigate } from 'react-router';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { GraduationCap } from 'lucide-react';
import { api } from '../../lib/api';
import { Badge } from '../../components/ui/Badge';
import { Button } from '../../components/ui/Button';
import { Card, CardBody, CardHead, CardTitle } from '../../components/ui/Card';
import { demanderNavigation } from '../../components/ui/EditionSection';
import { getErrorMessage } from '../../lib/errors';
import type { Travailleur } from '../../types/domain';
import SaisieDateFormation from './SaisieDateFormation';
import { libelleFormation } from './FormationAppareilLigne';
import { formationsAppareilKey, invalidateFormations } from './formationQueries';
import { useEtablissementId } from '../../context/EtablissementActifContext';

const nomComplet = (t: Travailleur) => `${t.prenom} ${t.nom}`;
const parNom = (a: Travailleur, b: Travailleur) =>
  a.nom.localeCompare(b.nom, 'fr', { sensitivity: 'base' }) || a.prenom.localeCompare(b.prenom, 'fr', { sensitivity: 'base' });

export default function TravailleursAffectes({ appareilId, designation }: { appareilId: number; designation: string }) {
  const etablissementId = useEtablissementId();
  const navigate = useNavigate();
  const queryClient = useQueryClient();
  const [saisie, setSaisie] = useState(false);
  const [coches, setCoches] = useState<Set<number>>(() => new Set());

  const legendId = useId();
  const declencheurRef = useRef<HTMLButtonElement>(null);
  const premiereCaseRef = useRef<HTMLDivElement>(null);
  // Le bouton « Saisir une formation » disparaît pendant la saisie : à la fermeture, le focus y revient.
  const retourFocus = useRef(false);

  const { data: travailleursBruts, error: erreurTravailleurs, isLoading: chargementTravailleurs } = useQuery({
    queryKey: ['travailleurs', etablissementId],
    queryFn: () => api.travailleur.list(etablissementId),
  });
  const { data: affectationsBrutes, error: erreurAffectations, isLoading: chargementAffectations } = useQuery({
    queryKey: formationsAppareilKey(appareilId),
    queryFn: () => api.formation.listForAppareil(appareilId),
  });
  // Sans la liste des travailleurs, « aucun travailleur affecté » serait faux : chargement et erreur
  // des deux requêtes sont traités ensemble.
  const isLoading = chargementTravailleurs || chargementAffectations;
  const error = erreurAffectations ?? erreurTravailleurs;
  // Réponse absente ou mal formée tolérée (liste vide) plutôt qu'un écran blanc.
  const travailleurs: Travailleur[] = Array.isArray(travailleursBruts) ? travailleursBruts : [];
  const affectations = Array.isArray(affectationsBrutes) ? affectationsBrutes : [];

  // Dates de tous les travailleurs formés à l'appareil, affectés ou non (date gardée au retrait).
  const dates = new Map(affectations.map((a) => [a.travailleur_id, a.date_formation]));
  const idsAffectes = new Set(affectations.filter((a) => a.affecte !== false).map((a) => a.travailleur_id));
  const affectes = travailleurs.filter((t) => idsAffectes.has(t.id)).sort(parNom);
  const tous = [...travailleurs].sort(parNom);
  const aFormer = affectes.filter((t) => !dates.get(t.id));

  const basculer = (id: number, coche: boolean) => {
    setCoches((prev) => {
      const next = new Set(prev);
      if (coche) next.add(id);
      else next.delete(id);
      return next;
    });
  };

  const fermer = () => {
    retourFocus.current = true;
    setSaisie(false);
    setCoches(new Set());
  };

  useEffect(() => {
    if (saisie) premiereCaseRef.current?.querySelector<HTMLInputElement>('input[type="checkbox"]')?.focus();
    else if (retourFocus.current) {
      retourFocus.current = false;
      declencheurRef.current?.focus();
    }
  }, [saisie]);

  const surTouche = (e: KeyboardEvent<HTMLFieldSetElement>) => {
    if (e.key === 'Escape') {
      e.stopPropagation();
      fermer();
    }
  };

  const enregistrer = async (date: string) => {
    await api.formation.set({ travailleurIds: [...coches], appareilId, dateFormation: date });
    invalidateFormations(queryClient);
    fermer();
  };

  const statut = (t: Travailleur) => {
    if (idsAffectes.has(t.id)) return libelleFormation(dates.get(t.id));
    const date = dates.get(t.id);
    return date ? `${libelleFormation(date)}, non affecté` : 'Non affecté';
  };

  return (
    <Card>
      <CardHead>
        <CardTitle>Travailleurs affectés</CardTitle>
        {!saisie && !isLoading && !error && travailleurs.length > 0 && (
          <Button ref={declencheurRef} size="sm" className="inline-flex items-center gap-1.5" onClick={() => setSaisie(true)}>
            <GraduationCap size={14} /> Saisir une formation
          </Button>
        )}
      </CardHead>
      <CardBody className="espace-y-4">
        {isLoading && <div className="text-[13px] text-textSoft">Chargement…</div>}
        {error && <div role="alert" className="text-[13px] text-danger">{getErrorMessage(error, 'Impossible de charger les travailleurs affectés')}</div>}
        {!isLoading && !error && affectes.length === 0 && (
          <div className="text-[13px] text-textMuted italic">
            Aucun travailleur affecté à cet appareil. Affectez-le depuis l'onglet Habilitation d'un travailleur, ou saisissez une formation.
          </div>
        )}
        {affectes.length > 0 && (
          <ul className="divide-y divide-border" aria-label={`Travailleurs affectés à ${designation}`}>
            {affectes.map((t) => (
              <li key={t.id} className="flex items-center gap-3 py-2.5">
                <button
                  type="button"
                  onClick={() => {
                    // Section de la fiche appareil modifiée : confirmation avant de quitter (lot O2).
                    const href = `/travailleurs/${t.id}?tab=hab`;
                    if (demanderNavigation(href)) navigate(href);
                  }}
                  className="text-[13.5px] font-semibold hover:underline text-left"
                >
                  {nomComplet(t)}
                </button>
                <Badge variant={dates.get(t.id) ? 'ok' : 'warn'} className="ml-auto">{statut(t)}</Badge>
              </li>
            ))}
          </ul>
        )}

        {saisie && (
          <fieldset className="border border-border rounded-md p-3 espace-y-3" data-testid="saisie-groupee-formation" onKeyDown={surTouche}>
            <legend id={legendId} className="px-1 text-[13px] font-semibold">Formation à {designation}</legend>
            <p className="text-[12.5px] text-textSoft">
              Cochez les travailleurs formés, puis saisissez la date de la formation. Une date déjà saisie est remplacée ;
              un travailleur non affecté se voit affecter l'appareil.
            </p>
            {aFormer.length > 0 && (
              <Button
                type="button"
                size="sm"
                variant="ghost"
                onClick={() => setCoches((prev) => new Set([...prev, ...aFormer.map((t) => t.id)]))}
              >
                Cocher les travailleurs à former ({aFormer.length})
              </Button>
            )}
            <div ref={premiereCaseRef} role="group" aria-labelledby={legendId} className="max-h-64 overflow-y-auto border border-border rounded bg-bg divide-y divide-border">
              {tous.map((t) => (
                <label key={t.id} className="flex items-center gap-3 px-3 py-2 cursor-pointer hover:bg-surface">
                  <input
                    type="checkbox"
                    checked={coches.has(t.id)}
                    onChange={(e) => basculer(t.id, e.target.checked)}
                    className="w-4 h-4 rounded cursor-pointer accent-accent"
                  />
                  <span className="text-[13px] flex-1 min-w-0">{nomComplet(t)}</span>
                  <span className="text-[12px] text-textSoft">{statut(t)}</span>
                </label>
              ))}
            </div>
            <SaisieDateFormation
              libelleBouton={coches.size > 1 ? `Enregistrer (${coches.size} travailleurs)` : 'Enregistrer'}
              contexte={designation}
              autoFocus={false}
              verifier={() => (coches.size === 0 ? 'Cochez au moins un travailleur formé.' : null)}
              onSubmit={enregistrer}
              onCancel={fermer}
            />
          </fieldset>
        )}
      </CardBody>
    </Card>
  );
}
