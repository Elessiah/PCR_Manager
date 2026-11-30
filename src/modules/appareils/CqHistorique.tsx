// Historique des cycles de contrôle qualité clos (et des internes détachés), replié par défaut.
// N'entre jamais dans le statut de l'appareil : purement informatif / traçabilité.
import { useId, useRef, useState } from 'react';
import { ChevronDown, ChevronRight } from 'lucide-react';
import { Badge } from '../../components/ui/Badge';
import { formatDateFr } from '../../lib/dates';
import { externeDate, interneLabel, type CqCycleHistorique, type CqInterneHistorique } from '../../lib/cqCycles';
import type { ControleQualite } from '../../types/domain';
import CqExterneSuppression from './CqExterneSuppression';

type Interne = CqInterneHistorique<ControleQualite>;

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

function InterneRow({ controle, cycle, closDate }: { controle: Interne; cycle?: CqCycleHistorique<ControleQualite>; closDate?: string }) {
  return (
    <li className="py-2 px-3 flex items-center gap-4 text-textMuted">
      <div className="flex-1 text-[13px]">{interneLabel(controle, cycle)}</div>
      <div className="text-right">
        <div className="text-[12.5px] font-mono">{formatDateFr(controle.date_echeance)}</div>
        {controle.etat === 'realise' && controle.date_realisation && (
          <div className="text-[11.5px] mt-0.5">Réalisé le {formatDateFr(controle.date_realisation)}</div>
        )}
      </div>
      <EtatBadge controle={controle} closDate={closDate} />
    </li>
  );
}

export default function CqHistorique({ history, orphans, onExterneDeleted }: {
  history: Array<CqCycleHistorique<ControleQualite>>;
  orphans: Interne[];
  onExterneDeleted?: () => void;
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
  const summary = [
    history.length > 0 && `${plural(history.length, 'cycle')} ${history.length > 1 ? 'précédents' : 'précédent'}`,
    orphans.length > 0 && `${plural(orphans.length, 'contrôle')} ${orphans.length > 1 ? 'détachés' : 'détaché'}`,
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
                    {boutonSupprimer}
                  </div>
                )}
              </CqExterneSuppression>
              {cycle.internes.length > 0 ? (
                <ul className="divide-y divide-border">
                  {cycle.internes.map(c => (
                    <InterneRow key={c.id} controle={c} cycle={cycle} closDate={cycle.closDate} />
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
                {orphans.map(c => <InterneRow key={c.id} controle={c} />)}
              </ul>
            </section>
          )}
        </div>
      )}
    </div>
  );
}
