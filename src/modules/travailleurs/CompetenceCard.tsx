import { Check } from 'lucide-react';
import { competenceStatus, competenceStatusLabel } from '../../lib/status';
import { formatDateFr } from '../../lib/dates';

/** Validation d'une compétence (générale ou par appareil) pour un travailleur. */
export interface CompetenceValidation {
  validated: number;
  date_validation: string | null;
  date_peremption: string | null;
}

interface CompetenceCardProps {
  libelle: string;
  /** Délai d'alerte (mois) de la compétence de référence. */
  alertMonths: number;
  competence: CompetenceValidation | undefined;
  /** Numéro affiché au-dessus du libellé (compétences par appareil). */
  numero?: number;
  disabled?: boolean;
  onClick: () => void;
}

/** Détail sous le statut : dates de validation et de péremption au format JJ/MM/AAAA. */
export function competenceStatusDetail(competence: CompetenceValidation | undefined, alertMonths: number): string {
  const st = competenceStatus(competence?.validated, competence?.date_peremption, alertMonths);
  if (!competence || st === null) return 'Non validée';
  const peremption = formatDateFr(competence.date_peremption, '');
  if (st === 'en_retard') return peremption ? `Expirée le ${peremption}` : competenceStatusLabel.en_retard;
  const parts = [competenceStatusLabel[st]];
  if (competence.date_validation) parts.push(`validée le ${formatDateFr(competence.date_validation)}`);
  parts.push(peremption ? `jusqu'au ${peremption}` : 'sans péremption');
  return parts.join(' · ');
}

/** Carte cliquable d'une compétence dans l'onglet Habilitation : couleur et libellé du statut. */
export default function CompetenceCard({ libelle, alertMonths, competence, numero, disabled, onClick }: CompetenceCardProps) {
  const st = competenceStatus(competence?.validated, competence?.date_peremption, alertMonths);

  const cardClass = st === null
    ? 'bg-surface border-border hover:border-textMuted'
    : st === 'en_retard' ? 'bg-dangerBg border-dangerBorder'
    : st === 'a_prevoir' ? 'bg-warnBg border-warnBorder'
    : 'bg-okBg border-okBorder';

  const checkboxClass = st === null
    ? 'bg-white border-borderStrong'
    : st === 'en_retard' ? 'bg-danger border-danger'
    : st === 'a_prevoir' ? 'bg-warn border-warn'
    : 'bg-ok border-ok';

  const textClass = st === null
    ? 'text-text'
    : st === 'en_retard' ? 'font-semibold text-danger'
    : st === 'a_prevoir' ? 'font-semibold text-warn'
    : 'font-semibold text-ok';

  return (
    <button
      type="button"
      onClick={onClick}
      disabled={disabled}
      className={`flex items-center gap-3 px-3 py-2.5 rounded border transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-accent disabled:opacity-60 disabled:cursor-not-allowed enabled:cursor-pointer ${cardClass}`}
    >
      <div className={`w-5 h-5 rounded-[3px] border-[1.5px] flex-shrink-0 flex items-center justify-center ${checkboxClass}`}>
        {st === 'en_retard'
          ? <span className="text-white text-[10px] font-bold leading-none">!</span>
          : st !== null && <Check size={10} className="text-white" strokeWidth={3} />}
      </div>
      <div className="flex-1 min-w-0 text-left">
        {numero !== undefined && (
          <div className="text-xs text-textMuted mono">{String(numero).padStart(2, '0')}</div>
        )}
        <div className={`text-xs ${textClass}`}>
          {libelle}
        </div>
        <div className="text-xs text-textMuted mt-0.5">
          {competenceStatusDetail(competence, alertMonths)}
        </div>
      </div>
    </button>
  );
}
