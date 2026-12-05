// Échéances des compétences d'un travailleur, partagées par la page Actions et la sidebar.
// Même règle que l'onglet Habilitation et le tableau de bord : competenceStatus() sur date_peremption,
// seules les validations des compétences propres à un appareil comptent (les compétences générales
// sont remplacées par l'évaluation des compétences, lot F), et seulement celles encore exigées
// (`requis` : appareil affecté et lié).

import { competenceStatus } from './status';
import type { CompetenceRef, CompetenceTravailleur } from '../types/domain';

export interface CompetenceDeadline {
  /** Identifiant stable (travailleur + compétence [+ appareil]). */
  id: string;
  libelle: string;
  /** date_peremption ISO (toujours renseignée : une compétence sans péremption n'a pas d'échéance). */
  deadline: string;
  alertMonths: number;
}

export function competenceDeadlines(
  refs: readonly CompetenceRef[],
  parAppareil: readonly CompetenceTravailleur[],
  appareilLabel: (appareilId: number) => string | undefined,
): CompetenceDeadline[] {
  // Les listes viennent de requêtes : on tolère une réponse absente ou mal formée plutôt que de planter la page.
  const list = <T,>(x: readonly T[] | undefined): readonly T[] => (Array.isArray(x) ? x : []);
  refs = list(refs);
  const out: CompetenceDeadline[] = [];
  const push = (
    id: string,
    ref: CompetenceRef | undefined,
    comp: { validated: number; date_peremption: string | null },
    suffix: string,
  ) => {
    if (!ref || ref.propre_appareil !== 1 || !comp.date_peremption) return;
    const st = competenceStatus(comp.validated, comp.date_peremption, ref.duree_alerte_mois);
    if (st !== 'a_prevoir' && st !== 'en_retard') return;
    out.push({
      id,
      libelle: `${st === 'en_retard' ? 'Compétence expirée' : 'Compétence à renouveler'} : ${ref.libelle}${suffix}`,
      deadline: comp.date_peremption,
      alertMonths: ref.duree_alerte_mois,
    });
  };
  list(parAppareil).forEach((c) => {
    // Appareil retiré du travailleur ou n'exigeant plus la compétence : validation conservée mais
    // plus exigée, absente de l'onglet Habilitation et de competences_ok, donc sans échéance.
    if (c.requis === false) return;
    const label = appareilLabel(c.appareil_id);
    push(`a-${c.appareil_id}-${c.competence_ref_id}`, refs.find((r) => r.id === c.competence_ref_id), c, label ? ` (${label})` : '');
  });
  return out;
}
