// Ligne d'un appareil assigné dans la carte « Appareils et formation » de l'onglet Habilitation
// (lot G) : « Formé le JJ/MM/AAAA » ou « À former », saisie / modification de la date, effacement
// avec confirmation sur place (l'appareil repasse « À former »), retrait de l'appareil.

import { useEffect, useRef, useState, type KeyboardEvent } from 'react';
import { useQueryClient } from '@tanstack/react-query';
import { ArrowUpRight, Monitor, X } from 'lucide-react';
import { api } from '../../lib/api';
import { Badge } from '../../components/ui/Badge';
import { Button } from '../../components/ui/Button';
import { FormError } from '../../components/ui';
import { formatDateFr } from '../../lib/dates';
import { getErrorMessage } from '../../lib/errors';
import SaisieDateFormation from './SaisieDateFormation';
import { invalidateFormations } from './formationQueries';

/** Libellé du statut de formation d'un appareil assigné. */
export function libelleFormation(date: string | null | undefined): string {
  return date ? `Formé le ${formatDateFr(date)}` : 'À former';
}

interface Props {
  travailleurId: number;
  appareil: { id: number; designation: string };
  /** Date de formation enregistrée (AAAA-MM-JJ), null : « À former ». */
  dateFormation: string | null;
  onOuvrirAppareil: () => void;
  onRetirer: () => void;
}

export default function FormationAppareilLigne({ travailleurId, appareil, dateFormation, onOuvrirAppareil, onRetirer }: Props) {
  const queryClient = useQueryClient();
  const [mode, setMode] = useState<'affichage' | 'saisie' | 'effacer'>('affichage');
  const [erreur, setErreur] = useState<string | null>(null);
  const [effacement, setEffacement] = useState(false);
  const designation = appareil.designation;
  const ligneRef = useRef<HTMLLIElement>(null);
  const effacerAnnulerRef = useRef<HTMLButtonElement>(null);
  // Le bouton qui avait le focus disparaît à la fermeture de la saisie / confirmation : le focus
  // revient sur l'action principale de la ligne (clavier et lecteur d'écran).
  const retourFocus = useRef(false);

  const fermer = () => {
    retourFocus.current = true;
    setMode('affichage');
  };

  useEffect(() => {
    if (mode === 'effacer') effacerAnnulerRef.current?.focus();
    else if (mode === 'affichage' && retourFocus.current) {
      retourFocus.current = false;
      ligneRef.current?.querySelector<HTMLElement>('[data-action-principale]')?.focus();
    }
  }, [mode]);

  const surToucheEffacer = (e: KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'Escape' && !effacement) {
      e.stopPropagation();
      fermer();
    }
  };

  const enregistrer = async (date: string) => {
    await api.formation.set({ travailleurIds: [travailleurId], appareilId: appareil.id, dateFormation: date });
    invalidateFormations(queryClient);
    fermer();
  };

  const effacer = async () => {
    if (effacement) return;
    setEffacement(true);
    setErreur(null);
    try {
      await api.formation.delete(travailleurId, appareil.id);
      invalidateFormations(queryClient);
      fermer();
    } catch (err) {
      setErreur(getErrorMessage(err, "Impossible d'effacer la formation"));
    } finally {
      setEffacement(false);
    }
  };

  return (
    <li ref={ligneRef} className="py-3 space-y-2" data-testid={`formation-appareil-${appareil.id}`}>
      <div className="flex items-center gap-3 flex-wrap">
        <Monitor size={14} className="text-textMuted flex-shrink-0" aria-hidden="true" />
        <button
          type="button"
          onClick={onOuvrirAppareil}
          className="inline-flex items-center gap-1 text-[13.5px] font-semibold hover:underline text-left group"
        >
          {designation}
          <ArrowUpRight size={11} className="shrink-0 opacity-0 group-hover:opacity-100 transition-opacity" aria-hidden="true" />
        </button>
        <Badge variant={dateFormation ? 'ok' : 'warn'}>{libelleFormation(dateFormation)}</Badge>
        <div className="ml-auto flex items-center gap-1.5">
          {mode === 'affichage' && (
            <>
              <Button
                size="sm"
                variant={dateFormation ? 'ghost' : 'default'}
                data-action-principale=""
                onClick={() => { setErreur(null); setMode('saisie'); }}
                aria-label={`${dateFormation ? 'Modifier la date de formation' : 'Saisir la formation'} : ${designation}`}
              >
                {dateFormation ? 'Modifier' : 'Saisir la formation'}
              </Button>
              {dateFormation && (
                <Button
                  size="sm"
                  variant="dangerGhost"
                  onClick={() => { setErreur(null); setMode('effacer'); }}
                  aria-label={`Effacer la date de formation : ${designation}`}
                >
                  Effacer
                </Button>
              )}
            </>
          )}
          <button
            type="button"
            onClick={onRetirer}
            disabled={mode !== 'affichage'}
            aria-label={`Retirer ${designation}`}
            title="Retirer cet appareil (la date de formation est conservée)"
            className="inline-flex items-center justify-center w-8 h-8 rounded-full text-textMuted hover:text-danger hover:bg-dangerBg transition-colors disabled:opacity-40 disabled:pointer-events-none"
          >
            <X size={14} aria-hidden="true" />
          </button>
        </div>
      </div>

      {mode === 'saisie' && (
        <div className="pl-6">
          <SaisieDateFormation
            initiale={dateFormation}
            contexte={designation}
            onSubmit={enregistrer}
            onCancel={fermer}
          />
        </div>
      )}

      {mode === 'effacer' && (
        <div role="alert" className="pl-6 text-[13px] space-y-2" onKeyDown={surToucheEffacer}>
          <p>
            Effacer la date de formation à <strong>{designation}</strong> ? L'appareil repassera « À former ».
          </p>
          <FormError>{erreur}</FormError>
          <div className="flex gap-2 justify-end">
            <Button ref={effacerAnnulerRef} size="sm" variant="ghost" onClick={fermer} disabled={effacement}>
              Annuler
            </Button>
            <Button size="sm" variant="primary" className="bg-danger hover:bg-danger/90" onClick={effacer} disabled={effacement}>
              {effacement ? 'Effacement…' : 'Effacer la date'}
            </Button>
          </div>
        </div>
      )}
    </li>
  );
}
