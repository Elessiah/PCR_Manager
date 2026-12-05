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
/** Dernières évaluations pas encore lues (ou illisibles) : libellé neutre, jamais « Non évalué »
 *  pour un travailleur peut-être évalué. */
export const EVALUATION_REQUISE = 'Évaluation requise';

export function competenceActions(
  details: HabilitationDetails | undefined,
  derniereEvaluation: EvaluationResume | undefined,
  /** Faux tant que les dernières évaluations ne sont pas lues : `derniereEvaluation` absente
   *  ne veut alors pas dire « jamais évalué ». */
  dernieresConnues = true,
): CompetenceAction[] {
  if (!details) return [];
  const out: CompetenceAction[] = [];
  // Réponse sans le détail (ancien format) : competences_ok seul.
  const appareilsOk = details.competences_appareils_ok ?? (details.evaluation_ok === undefined ? details.competences_ok : true);
  if (appareilsOk === false) out.push({ id: 'competences', libelle: 'Compétences non validées' });
  if (details.evaluation_ok === false) {
    const libelle = derniereEvaluation
      ? EVALUATION_A_COMPLETER
      : dernieresConnues
        ? EVALUATION_A_REALISER
        : EVALUATION_REQUISE;
    out.push({ id: 'evaluation', libelle });
  }
  return out;
}
