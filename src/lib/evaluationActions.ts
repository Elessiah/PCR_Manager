// Actions liées aux compétences d'un travailleur, partagées par la page Actions, la barre
// latérale et le tableau de bord : « Évaluation à réaliser / à compléter » (évaluation des
// compétences par grille, lot F, exigée seulement pour un travailleur affecté à un appareil) et
// « À former : <appareil> » (lot G : appareil assigné sans date de formation). Décisions de
// l'utilisateur. Sans échéance : ces actions sont « non renseignées » (jamais dans la cloche).

import type { AFormer, EvaluationResume, HabilitationDetails } from '../types/domain';

export interface CompetenceAction {
  /** Identifiant stable dans le travailleur. */
  id: 'evaluation';
  libelle: string;
}

export interface FormationAction {
  /** Identifiant stable dans le travailleur. */
  id: string;
  appareilId: number;
  libelle: string;
}

/** Libellé d'un appareil assigné sans date de formation. */
export function libelleAFormer(designation: string | undefined): string {
  return `À former : ${designation?.trim() || '(sans désignation)'}`;
}

/** Appareils assignés au travailleur sans date de formation (`api.formation.aFormer`), un par
 *  appareil. Liste absente ou mal formée tolérée. */
export function formationActions(
  aFormer: readonly AFormer[] | undefined,
  travailleurId: number,
  designation: (appareilId: number) => string | undefined,
): FormationAction[] {
  return (Array.isArray(aFormer) ? aFormer : [])
    .filter((f) => f.travailleur_id === travailleurId)
    .map((f) => ({ id: `formation-${f.appareil_id}`, appareilId: f.appareil_id, libelle: libelleAFormer(designation(f.appareil_id)) }));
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
  // La formation aux appareils (`formations_ok`) a ses propres actions : `formationActions`.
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
