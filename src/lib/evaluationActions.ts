// Actions liées aux compétences d'un travailleur (lot F), partagées par la page Actions, la
// barre latérale et le tableau de bord : « Compétences non validées » (compétences propres aux
// appareils) et « Évaluation à réaliser / à compléter » (évaluation des compétences par grille,
// exigée seulement pour un travailleur affecté à un appareil — décision de l'utilisateur).
// Sans échéance : ces actions sont « non renseignées ».

import type { EvaluationResume, HabilitationDetails } from '../types/domain';

export interface CompetenceAction {
  /** Identifiant stable dans le travailleur. */
  id: 'competences' | 'evaluation';
  libelle: string;
}

export const EVALUATION_A_REALISER = 'Non évalué';
export const EVALUATION_A_COMPLETER = 'Évaluation à compléter';

export function competenceActions(
  details: HabilitationDetails | undefined,
  derniereEvaluation: EvaluationResume | undefined,
): CompetenceAction[] {
  if (!details) return [];
  const out: CompetenceAction[] = [];
  // Réponse sans le détail (ancien format) : competences_ok seul.
  const appareilsOk = details.competences_appareils_ok ?? (details.evaluation_ok === undefined ? details.competences_ok : true);
  if (appareilsOk === false) out.push({ id: 'competences', libelle: 'Compétences non validées' });
  if (details.evaluation_ok === false) {
    out.push({ id: 'evaluation', libelle: derniereEvaluation ? EVALUATION_A_COMPLETER : EVALUATION_A_REALISER });
  }
  return out;
}
