import React, { useEffect, useState } from 'react';
import { useParams, useNavigate, useSearchParams } from 'react-router';
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { api } from '../../lib/api';
import { Avatar } from '../../components/ui/Avatar';
import { Badge } from '../../components/ui/Badge';
import { Button } from '../../components/ui/Button';
import { FormError } from '../../components/ui/FormField';
import { toast } from 'sonner';
import { getErrorMessage } from '../../lib/errors';
import { useClicFond } from '../../hooks/useClicFond';
import TravailleurFormFields from './TravailleurFormFields';
import { normalizeTravailleur, travailleurToValues, useTravailleurForm } from './travailleurForm';
import { ChevronLeft, Users, Shield, Pencil, Trash2 } from 'lucide-react';
import { statusToBadgeVariant } from '../../lib/status';
import { HAB_ITEM_TYPES, habilitationItemStatuses, useAlertDelayConfig, type AlertDelayConfig } from '../../lib/alertDelays';
import { fonctionLabel } from '../../lib/labels';
import { normalizeDateValue } from '../../lib/dates';
import DonneesPersonnellesTab from './DonneesPersonnellesTab';
import HabilitationTab from './HabilitationTab';
import type { Travailleur, Habilitation, HabilitationStatus } from '../../types/domain';

/** Calcule le statut global de l'habilitation à partir des données brutes,
 *  avec les mêmes délais d'alerte par item que HabilitationTab (travailleur > établissement > défaut).
 *  competences_ok : résultat du calcul backend (inclut la vérification des compétences).
 *  Si les dates saisies sont à jour mais qu'un item manque (dosimétrie non inscrite, date non
 *  renseignée) ou que les compétences ne sont pas validées → badge "Partielle". */
function computeHabBadgeFromRaw(
  hab: Habilitation | undefined,
  alertConfig: AlertDelayConfig,
  competences_ok?: boolean,
  statut?: HabilitationStatus['statut'],
) {
  if (!hab) return null;

  const items = habilitationItemStatuses(hab, alertConfig);
  const statuses = HAB_ITEM_TYPES.map(k => items[k].status);

  let worst: 'en_retard' | 'a_prevoir' | 'valide' | 'non_applicable' = 'non_applicable';
  if (statuses.includes('en_retard')) worst = 'en_retard';
  else if (statuses.includes('a_prevoir')) worst = 'a_prevoir';
  else if (statuses.includes('valide')) worst = 'valide';

  // Au moins une date saisie mais aucun des cinq critères du backend rempli (ex. seule la
  // dosimétrie passive est inscrite, avec ou sans formation périmée) : « Non validée », comme
  // la liste des travailleurs, quel que soit l'item le plus urgent.
  if (worst !== 'non_applicable' && statut === 'non_validee') return { label: 'Non validée', variant: 'danger' as const };

  // Toutes les dates saisies sont à jour mais un item manque (dosimétrie « Non inscrit »,
  // date non renseignée) ou des compétences ne sont pas validées → Partielle,
  // comme le statut backend (TravailleursList, Dashboard).
  if (worst === 'valide' && (statuses.includes('non_applicable') || competences_ok === false)) {
    return { label: 'Partielle', variant: statusToBadgeVariant['a_prevoir'] };
  }

  const labels: Record<typeof worst, string> = {
    en_retard: 'En retard',
    a_prevoir: 'À prévoir',
    valide: 'À jour',
    non_applicable: 'Non renseigné',
  };

  return { label: labels[worst], variant: statusToBadgeVariant[worst] };
}

export default function TravailleurFiche() {
  const { id } = useParams<{ id: string }>();
  const navigate = useNavigate();
  const [searchParams] = useSearchParams();
  const qc = useQueryClient();
  const [activeTab, setActiveTab] = useState<'perso' | 'hab'>(
    searchParams.get('tab') === 'hab' ? 'hab' : 'perso'
  );
  const [editOpen, setEditOpen] = useState(false);
  const [deleteOpen, setDeleteOpen] = useState(false);

  const { data: travailleur } = useQuery({
    queryKey: ['travailleur', id],
    queryFn: () => api.travailleur.get(Number(id!)),
    enabled: !!id,
  });

  // Données brutes : même clé que HabilitationTab → cache partagé, badge toujours cohérent
  const { data: habRaw } = useQuery({
    queryKey: ['habilitationRaw', Number(id)],
    queryFn: () => api.habilitation.getForTravailleur(Number(id!)),
    enabled: !!id,
  });

  // Statut calculé (inclut competences_ok) : même clé que HabilitationTab et TravailleursList
  const { data: habStatus } = useQuery<HabilitationStatus>({
    queryKey: ['habilitation', Number(id)],
    queryFn: () => api.habilitation.compute(Number(id!)),
    enabled: !!id,
  });

  const alertConfig = useAlertDelayConfig();

  const deleteMutation = useMutation({
    mutationFn: () => api.travailleur.delete(Number(id!)),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['travailleurs'] });
      // Ses formations aux appareils sont supprimées avec lui (« À former », fiches appareil).
      qc.invalidateQueries({ queryKey: ['formations'] });
      navigate('/travailleurs');
    },
    onError: (err: unknown) => {
      toast.error(getErrorMessage(err, 'Impossible de supprimer le travailleur'));
    },
  });

  if (!travailleur) return null;

  const habBadge = computeHabBadgeFromRaw(habRaw, alertConfig, habStatus?.details.competences_ok, habStatus?.statut);
  const anneeDebut = normalizeDateValue(travailleur.date_debut_activite)?.slice(0, 4);

  return (
    <div className="space-y-4">
      <button
        onClick={() => navigate('/travailleurs')}
        className="inline-flex items-center gap-1.5 text-textSoft text-[13px] hover:text-text transition-colors"
      >
        <ChevronLeft size={14} /> Travailleurs
      </button>

      <div className="flex items-center gap-4 mb-6">
        <Avatar name={`${travailleur.prenom} ${travailleur.nom}`} size={64} />
        <div className="flex-1">
          <h1 className="text-2xl font-bold tracking-tight">
            {travailleur.prenom} {travailleur.nom}
          </h1>
          <div className="flex items-center gap-2.5 flex-wrap text-[14px] text-textMuted mt-1">
            {travailleur.fonction && <span>{fonctionLabel(travailleur.fonction)}</span>}
            {travailleur.fonction && travailleur.categorie_reglementaire && <span>·</span>}
            {travailleur.categorie_reglementaire && <span>Catégorie {travailleur.categorie_reglementaire}</span>}
            {(travailleur.fonction || travailleur.categorie_reglementaire) && anneeDebut && <span>·</span>}
            {anneeDebut && <span>Depuis {anneeDebut}</span>}
          </div>
        </div>
        <div className="flex items-center gap-2">
          {habBadge && <Badge variant={habBadge.variant}>{habBadge.label}</Badge>}
          <Button className="inline-flex items-center gap-1.5" onClick={() => setEditOpen(true)}>
            <Pencil size={14} /> Modifier
          </Button>
          <Button variant="dangerGhost" className="inline-flex items-center gap-1.5" onClick={() => setDeleteOpen(true)}>
            <Trash2 size={14} /> Supprimer
          </Button>
        </div>
      </div>

      <div className="flex gap-1 border-b border-border mb-5 -mb-px">
        {[
          { value: 'perso', label: 'Données personnelles', icon: Users },
          { value: 'hab', label: 'Habilitation', icon: Shield },
        ].map(tab => (
          <button
            key={tab.value}
            onClick={() => setActiveTab(tab.value as 'perso' | 'hab')}
            className={`bg-transparent border-0 px-3.5 py-2.5 font-semibold text-[13.5px] inline-flex items-center gap-2 border-b-2 -mb-px transition-colors ${
              activeTab === tab.value
                ? 'text-accent border-accent'
                : 'text-textMuted border-transparent hover:text-text'
            }`}
          >
            <tab.icon size={14} /> {tab.label}
          </button>
        ))}
      </div>

      {activeTab === 'perso' && <DonneesPersonnellesTab travailleur={travailleur} />}
      {activeTab === 'hab' && <HabilitationTab travailleurId={Number(id!)} />}

      {editOpen && (
        <EditTravailleurModal
          travailleur={travailleur}
          onClose={() => setEditOpen(false)}
          onSaved={() => {
            qc.invalidateQueries({ queryKey: ['travailleur', id] });
            // L'onglet Habilitation lit le travailleur sous l'id numérique (numéros de dosimétrie).
            qc.invalidateQueries({ queryKey: ['travailleur', Number(id)] });
            qc.invalidateQueries({ queryKey: ['travailleurs'] });
            setEditOpen(false);
          }}
        />
      )}

      {deleteOpen && (
        <div style={{ marginTop: 0 }} className="fixed inset-0 bg-black/50 flex items-center justify-center z-50" onClick={() => setDeleteOpen(false)}>
          <div className="bg-surface border border-border rounded-lg shadow-lg w-full max-w-sm p-6" onClick={e => e.stopPropagation()}>
            <h2 className="text-lg font-semibold mb-2">Supprimer le travailleur</h2>
            <p className="text-sm text-textMuted mb-6">
              Êtes-vous sûr de vouloir supprimer <strong>{travailleur.prenom} {travailleur.nom}</strong> ? Cette action est irréversible.
            </p>
            <div className="flex gap-3 justify-end">
              <Button variant="ghost" onClick={() => setDeleteOpen(false)}>Annuler</Button>
              <Button
                variant="primary"
                className="bg-danger hover:bg-danger/90"
                onClick={() => deleteMutation.mutate()}
                disabled={deleteMutation.isPending}
              >
                {deleteMutation.isPending ? 'Suppression...' : 'Supprimer'}
              </Button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}

function EditTravailleurModal({ travailleur, onClose, onSaved }: {
  travailleur: Travailleur;
  onClose: () => void;
  onSaved: () => void;
}) {
  const form = useTravailleurForm(travailleurToValues(travailleur));
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    const handler = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); };
    window.addEventListener('keydown', handler);
    return () => window.removeEventListener('keydown', handler);
  }, [onClose]);

  const { mutate, isPending } = useMutation({
    mutationFn: (input: ReturnType<typeof normalizeTravailleur>) => api.travailleur.update({
      id: travailleur.id,
      etablissementId: travailleur.etablissement_id,
      ...input,
    }),
    onSuccess: onSaved,
    onError: (err: unknown) => setError(getErrorMessage(err, "Impossible d'enregistrer les modifications")),
  });

  // Fond : ne ferme que pour un vrai clic à côté (ni barre de défilement, ni sélection relâchée).
  const fond = useClicFond(onClose);

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (isPending || !form.checkBeforeSubmit()) return;
    setError(null);
    mutate(normalizeTravailleur(form.values));
  };

  return (
    <div ref={fond.fondRef} style={{ marginTop: 0 }} className="fixed inset-0 bg-black/50 flex items-center justify-center z-50 overflow-y-auto py-8" onMouseDown={fond.onMouseDown} onClick={fond.onClick}>
      <div className="bg-surface border border-border rounded-lg shadow-lg w-full max-w-2xl p-6 m-auto" onClick={e => e.stopPropagation()}>
        <h2 className="text-lg font-semibold mb-1">Modifier le travailleur</h2>
        <p className="text-xs text-textSoft mb-4">
          Les champs marqués <span className="text-danger">*</span> sont obligatoires. Dates au format JJ/MM/AAAA.
        </p>
        <form noValidate onSubmit={handleSubmit} className="space-y-4">
          <div className="grid grid-cols-2 gap-4">
            <TravailleurFormFields
              values={form.values}
              errors={form.errors}
              setField={form.setField}
              touch={form.touch}
              autoFocus
            />
          </div>
          <FormError>{error}</FormError>
          <div className="flex gap-3 justify-end pt-2">
            <Button variant="ghost" type="button" onClick={onClose}>Annuler</Button>
            <Button variant="primary" type="submit" disabled={isPending}>
              {isPending ? 'Enregistrement…' : 'Enregistrer'}
            </Button>
          </div>
        </form>
      </div>
    </div>
  );
}
