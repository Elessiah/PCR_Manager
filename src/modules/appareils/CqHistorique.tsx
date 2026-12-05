// Historique des cycles de contrôle qualité clos (et des internes détachés), replié par défaut.
// N'entre jamais dans le statut de l'appareil : purement informatif / traçabilité.
import { useEffect, useId, useRef, useState, type ReactNode } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { ChevronDown, ChevronRight, Trash2 } from 'lucide-react';
import { api } from '../../lib/api';
import { Badge } from '../../components/ui/Badge';
import { Button } from '../../components/ui/Button';
import { FormError } from '../../components/ui/FormField';
import { formatDateFr } from '../../lib/dates';
import { getErrorMessage } from '../../lib/errors';
import { dateSaisie, externeDate, interneLabel, isRealise, type CqCycleHistorique, type CqInterneHistorique } from '../../lib/cqCycles';
import type { ControleQualite } from '../../types/domain';
import CqExterneSuppression from './CqExterneSuppression';
import { CqDateBadge, CqDateButton, cqDateEtat } from './CqDateAction';

type Interne = CqInterneHistorique<ControleQualite>;
/** Rendu du rapport PDF d'un contrôle (null s'il n'est pas réalisé). */
type RapportRendu = (c: ControleQualite, libelle: string) => ReactNode;

function EtatBadge({ controle, closDate }: { controle: Interne; closDate?: string }) {
  if (controle.etat === 'realise') {
    return <Badge variant="ok">Réalisé</Badge>;
  }
  if (controle.etat === 'manque') {
    return (
      <Badge
        variant="danger"
        className="opacity-70"
        title={`Échéance du ${formatDateFr(controle.date_echeance)} dépassée avant le contrôle externe suivant du ${formatDateFr(closDate)}`}
      >
        Manqué
      </Badge>
    );
  }
  return <Badge variant="neutral" icon={null}>Non réalisé (cycle clos)</Badge>;
}

function InterneRow({ controle, cycle, closDate, action, onCompleterDate, rapport, children }: {
  controle: Interne;
  /** Rapport PDF du contrôle réalisé (lot H). */
  rapport?: RapportRendu;
  /** Ouvre la modale de saisie de la date (« Réalisé » sans date, ou date dans le futur). */
  onCompleterDate?: (c: ControleQualite) => void;
  cycle?: CqCycleHistorique<ControleQualite>;
  closDate?: string;
  /** Bouton en fin de ligne (contrôle détaché non réalisé : « Supprimer »). */
  action?: ReactNode;
  /** Contenu sous la ligne (confirmation de suppression). */
  children?: ReactNode;
}) {
  return (
    <li className="py-2 px-3 text-textMuted">
      <div className="flex items-center gap-4">
        <div className="flex-1 text-[13px]">{interneLabel(controle, cycle)}</div>
        <div className="text-right">
          <div className="text-[12.5px] font-mono">{formatDateFr(controle.date_echeance)}</div>
          {controle.etat === 'realise' && (
            <div className="text-[11.5px] mt-0.5">
              {dateSaisie(controle.date_realisation) ? `Réalisé le ${formatDateFr(dateSaisie(controle.date_realisation))}` : 'Date de réalisation non saisie'}
            </div>
          )}
        </div>
        <EtatBadge controle={controle} closDate={closDate} />
        <CqDateBadge controle={controle} />
        {onCompleterDate && <CqDateButton controle={controle} libelle={interneLabel(controle, cycle)} onClick={onCompleterDate} />}
        {rapport?.(controle, `${interneLabel(controle, cycle)}, échéance du ${formatDateFr(controle.date_echeance)}`)}
        {action}
      </div>
      {children}
    </li>
  );
}

/** Contrôle détaché non réalisé (son CQ externe a été supprimé alors qu'il était renseigné) :
 *  il ne compte plus nulle part et ne peut plus être saisi, on peut donc le supprimer, après
 *  une confirmation en ligne. Les contrôles détachés réalisés restent (traces réglementaires). */
function DetacheNonRealiseRow({ controle, onDeleted }: { controle: Interne; onDeleted: () => void }) {
  const qc = useQueryClient();
  const [confirmation, setConfirmation] = useState(false);
  const annulerRef = useRef<HTMLButtonElement>(null);
  const boutonRef = useRef<HTMLButtonElement>(null);
  const libelle = `${interneLabel(controle)} non réalisé, échéance du ${formatDateFr(controle.date_echeance)}`;

  const mutation = useMutation({
    mutationFn: () => api.controleQualite.delete(controle.id),
    onSuccess: async () => {
      await qc.invalidateQueries({ queryKey: ['controles'] });
      onDeleted();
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

  return (
    <InterneRow
      controle={controle}
      action={(
        <Button
          ref={boutonRef}
          variant="dangerGhost"
          size="sm"
          className="inline-flex items-center gap-1.5"
          onClick={() => setConfirmation(true)}
          disabled={confirmation}
          aria-expanded={confirmation}
          aria-label={`Supprimer le contrôle détaché : ${libelle}`}
        >
          <Trash2 size={12} /> Supprimer
        </Button>
      )}
    >
      {confirmation && (
        <div
          role="group"
          aria-label={`Confirmer la suppression du contrôle détaché : ${libelle}`}
          className="mt-2 p-3 rounded-lg border border-dangerBorder bg-dangerBg space-y-2"
          onKeyDown={e => {
            if (e.key === 'Escape' && !mutation.isPending) {
              e.stopPropagation();
              fermer();
            }
          }}
        >
          <p className="text-[13px] font-semibold text-danger">Supprimer ce contrôle détaché ?</p>
          <ul className="text-[12.5px] text-text space-y-0.5 list-disc pl-5">
            <li>Ses informations saisies (réalisé par, organisme, observations) seront perdues.</li>
            <li>Cette action est irréversible.</li>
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
    </InterneRow>
  );
}

export default function CqHistorique({ history, orphans, onExterneDeleted, onCompleterDate, rapport }: {
  rapport?: RapportRendu;
  history: Array<CqCycleHistorique<ControleQualite>>;
  orphans: Interne[];
  onExterneDeleted?: () => void;
  onCompleterDate?: (c: ControleQualite) => void;
}) {
  const [open, setOpen] = useState(false);
  const panelId = useId();
  const toggleRef = useRef<HTMLButtonElement>(null);
  // Après la suppression d'un ancien cycle, le focus reste dans l'historique (bouton
  // « Historique ») ; s'il n'y a plus d'historique, le parent le place ailleurs.
  const focusApresSuppression = () => setTimeout(() => {
    if (toggleRef.current) toggleRef.current.focus();
    else onExterneDeleted?.();
  }, 0);
  if (history.length === 0 && orphans.length === 0) return null;
  const plural = (n: number, word: string) => `${n} ${word}${n > 1 ? 's' : ''}`;
  const aDater = [...history.flatMap(h => [h.externe, ...h.internes]), ...orphans].filter(c => cqDateEtat(c) !== null).length;
  const summary = [
    history.length > 0 && `${plural(history.length, 'cycle')} ${history.length > 1 ? 'précédents' : 'précédent'}`,
    orphans.length > 0 && `${plural(orphans.length, 'contrôle')} ${orphans.length > 1 ? 'détachés' : 'détaché'}`,
    aDater > 0 && `${aDater} ${aDater > 1 ? 'dates à compléter ou vérifier' : 'date à compléter ou vérifier'}`,
  ].filter(Boolean).join(', ');

  return (
    <div className="border-t border-border pt-3">
      <button
        ref={toggleRef}
        type="button"
        aria-expanded={open}
        aria-controls={open ? panelId : undefined}
        onClick={() => setOpen(o => !o)}
        className="inline-flex items-center gap-1.5 text-[13px] font-semibold text-textSoft hover:text-text"
      >
        {open ? <ChevronDown size={14} /> : <ChevronRight size={14} />}
        Historique ({summary})
      </button>
      {open && (
        <div id={panelId} className="mt-3 space-y-3">
          {history.map(cycle => (
            <section key={cycle.externe.id} className="rounded-lg border border-border" aria-label={`Cycle du ${formatDateFr(externeDate(cycle.externe))}`}>
              <CqExterneSuppression externe={cycle.externe} internes={cycle.internes} onDeleted={focusApresSuppression}>
                {boutonSupprimer => (
                  <div className="px-3 py-2 text-[13px] font-semibold border-b border-border flex items-center gap-3">
                    <div className="flex-1">
                      Cycle du {formatDateFr(externeDate(cycle.externe))}
                      <span className="font-normal text-textSoft"> · clos par le contrôle externe du {formatDateFr(cycle.closDate)}</span>
                    </div>
                    <CqDateBadge controle={cycle.externe} />
                    {onCompleterDate && <CqDateButton controle={cycle.externe} libelle={`contrôle externe du cycle du ${formatDateFr(externeDate(cycle.externe))}`} onClick={onCompleterDate} />}
                    {rapport?.(cycle.externe, `contrôle externe du cycle du ${formatDateFr(externeDate(cycle.externe))}`)}
                    {boutonSupprimer}
                  </div>
                )}
              </CqExterneSuppression>
              {cycle.internes.length > 0 ? (
                <ul className="divide-y divide-border">
                  {cycle.internes.map(c => (
                    <InterneRow key={c.id} controle={c} cycle={cycle} closDate={cycle.closDate} onCompleterDate={onCompleterDate} rapport={rapport} />
                  ))}
                </ul>
              ) : (
                <p className="px-3 py-2 text-[12.5px] text-textSoft">Aucun contrôle interne rattaché.</p>
              )}
            </section>
          ))}
          {orphans.length > 0 && (
            <section className="rounded-lg border border-border" aria-label="Contrôles détachés">
              <div className="px-3 py-2 text-[13px] font-semibold border-b border-border">
                Contrôles détachés
                <span className="font-normal text-textSoft"> · contrôle externe de rattachement supprimé</span>
              </div>
              <ul className="divide-y divide-border">
                {orphans.map(c => (isRealise(c)
                  ? <InterneRow key={c.id} controle={c} onCompleterDate={onCompleterDate} rapport={rapport} />
                  : <DetacheNonRealiseRow key={c.id} controle={c} onDeleted={focusApresSuppression} />))}
              </ul>
            </section>
          )}
        </div>
      )}
    </div>
  );
}
