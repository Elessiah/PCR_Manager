// Suppression d'un CQ externe depuis la fiche appareil, avec confirmation en ligne qui
// annonce le sort de ses contrôles internes (même règle que supprimer_controle_qualite,
// Rust) : les internes non réalisés et vierges sont supprimés, les internes réalisés ou
// renseignés (réalisé par, organisme, observations) sont conservés, détachés, dans l'historique.
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { Trash2 } from 'lucide-react';
import { api } from '../../lib/api';
import { Button } from '../../components/ui/Button';
import { FormError } from '../../components/ui/FormField';
import { formatDateFr } from '../../lib/dates';
import { getErrorMessage } from '../../lib/errors';
import { aDesDonnees, dateVide, isRealise } from '../../lib/cqCycles';
import type { ControleQualite } from '../../types/domain';

type Cq = Pick<ControleQualite, 'id' | 'statut' | 'date_echeance'> & {
  date_realisation?: string | null;
  realise_par?: string | null;
  organisme?: string | null;
  observations?: string | null;
};

/** Phrases de la confirmation : conséquences de la suppression sur le cycle. */
export function consequencesSuppression(internes: Cq[], referenceSuivanteDate?: string | null): string[] {
  const nonRealises = internes.filter(c => !isRealise(c) && !aDesDonnees(c)).length;
  const renseignes = internes.filter(c => !isRealise(c) && aDesDonnees(c)).length;
  const realises = internes.length - nonRealises - renseignes;
  const phrases: string[] = [];
  if (nonRealises > 0) {
    phrases.push(nonRealises > 1
      ? `Ses ${nonRealises} contrôles internes non réalisés seront supprimés.`
      : 'Son contrôle interne non réalisé sera supprimé.');
  }
  if (realises > 0) {
    phrases.push(realises > 1
      ? `Ses ${realises} contrôles internes réalisés seront conservés dans l'historique (« Contrôles détachés »).`
      : "Son contrôle interne réalisé sera conservé dans l'historique (« Contrôles détachés »).");
  }
  if (renseignes > 0) {
    phrases.push(renseignes > 1
      ? `Ses ${renseignes} contrôles internes non réalisés mais renseignés (réalisé par, organisme ou observations) seront conservés dans l'historique (« Contrôles détachés »).`
      : "Son contrôle interne non réalisé mais renseigné (réalisé par, organisme ou observations) sera conservé dans l'historique (« Contrôles détachés »).");
  }
  if (internes.length === 0) phrases.push('Aucun contrôle interne ne lui est rattaché.');
  if (referenceSuivanteDate) {
    phrases.push(`Le contrôle externe du ${formatDateFr(referenceSuivanteDate)} redevient la référence du cycle : ses contrôles internes non réalisés compteront à nouveau dans les alertes.`);
  }
  phrases.push('Cette action est irréversible.');
  return phrases;
}

export default function CqExterneSuppression({ externe, internes, referenceSuivanteDate, onDeleted, children }: {
  externe: Cq;
  /** Internes rattachés à cet externe. */
  internes: Cq[];
  /** Date du CQ externe qui deviendrait la référence (suppression du cycle courant). */
  referenceSuivanteDate?: string | null;
  onDeleted?: () => void;
  /** Rendu de la ligne de l'externe, qui place le bouton « Supprimer ». */
  children: (bouton: ReactNode) => ReactNode;
}) {
  const qc = useQueryClient();
  const [confirmation, setConfirmation] = useState(false);
  const annulerRef = useRef<HTMLButtonElement>(null);
  const boutonRef = useRef<HTMLButtonElement>(null);
  const date = formatDateFr((dateVide(externe.date_realisation) ? externe.date_echeance : externe.date_realisation!).slice(0, 10));

  const mutation = useMutation({
    mutationFn: () => api.controleQualite.delete(externe.id),
    onSuccess: async () => {
      await qc.invalidateQueries({ queryKey: ['controles'] });
      onDeleted?.();
    },
    onError: () => {
      qc.invalidateQueries({ queryKey: ['controles'] });
    },
  });

  useEffect(() => {
    if (confirmation) annulerRef.current?.focus();
  }, [confirmation]);

  const fermer = () => {
    setConfirmation(false);
    mutation.reset();
    setTimeout(() => boutonRef.current?.focus(), 0);
  };

  const bouton = (
    <Button
      ref={boutonRef}
      variant="dangerGhost"
      size="sm"
      className="inline-flex items-center gap-1.5"
      onClick={() => setConfirmation(true)}
      disabled={confirmation}
      aria-expanded={confirmation}
      aria-label={`Supprimer le contrôle qualité externe du ${date}`}
    >
      <Trash2 size={12} /> Supprimer
    </Button>
  );

  return (
    <div>
      {children(bouton)}
      {confirmation && (
        <div
          role="group"
          aria-label={`Confirmer la suppression du contrôle qualité externe du ${date}`}
          className="mt-2 p-3 rounded-lg border border-dangerBorder bg-dangerBg space-y-2"
          onKeyDown={e => {
            if (e.key === 'Escape' && !mutation.isPending) {
              e.stopPropagation();
              fermer();
            }
          }}
        >
          <p className="text-[13px] font-semibold text-danger">Supprimer le contrôle qualité externe du {date} ?</p>
          <ul className="text-[12.5px] text-text space-y-0.5 list-disc pl-5">
            {consequencesSuppression(internes, referenceSuivanteDate).map(p => <li key={p}>{p}</li>)}
          </ul>
          {mutation.isError && (
            <FormError>{getErrorMessage(mutation.error, 'Impossible de supprimer le contrôle qualité')}</FormError>
          )}
          <div className="flex gap-2 justify-end">
            <Button ref={annulerRef} variant="ghost" size="sm" onClick={fermer} disabled={mutation.isPending}>
              Annuler
            </Button>
            <Button
              variant="primary"
              size="sm"
              className="bg-danger hover:bg-danger/90"
              onClick={() => mutation.mutate()}
              disabled={mutation.isPending}
            >
              {mutation.isPending ? 'Suppression...' : 'Confirmer la suppression'}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}
