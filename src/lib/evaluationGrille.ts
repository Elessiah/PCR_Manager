// Grille d'évaluation des compétences (lot F) : 14 items fixes en 3 sections, communs à toutes
// les fonctions (décision de l'utilisateur). Même liste que `ITEMS` dans
// src-tauri/src/commands/evaluation.rs (codes stables : ne jamais les renommer).

import type { Cotation, Evaluation, EvaluationResume } from '../types/domain';

export interface ItemGrille {
  code: string;
  section: string;
  libelle: string;
}

export const SECTIONS = ['Suivis dosimétriques', "En salle d'intervention", 'Démarche qualité'] as const;

export const ITEMS_GRILLE: readonly ItemGrille[] = [
  { code: 'dosimetre_passif', section: SECTIONS[0], libelle: 'Porter son dosimètre passif' },
  { code: 'dosimetre_operationnel', section: SECTIONS[0], libelle: 'Porter son dosimètre opérationnel' },
  { code: 'epi', section: SECTIONS[0], libelle: 'Porter les EPI' },
  { code: 'mise_sous_tension', section: SECTIONS[1], libelle: "Mise sous tension et hors tension de l'appareil" },
  { code: 'mise_en_marche', section: SECTIONS[1], libelle: "Mise en marche de l'appareil" },
  { code: 'enregistrement_patient', section: SECTIONS[1], libelle: 'Enregistrer le patient à la console après vérification de son identité' },
  {
    code: 'patients_a_risques',
    section: SECTIONS[1],
    libelle: 'Détecter les patients à risques (femme enceinte, examens RX itératifs, patient en surpoids, radiosensibilité spécifique)',
  },
  {
    code: 'protocole_acquisition',
    section: SECTIONS[1],
    libelle: "Vérifier que le protocole d'acquisition de l'appareil est adapté pendant toute la durée de l'examen",
  },
  { code: 'dose_patient', section: SECTIONS[1], libelle: 'Tracer la dose patient dans HM Bloc per-opératoire et Atout cœur' },
  { code: 'depassements_dose_patients', section: SECTIONS[1], libelle: 'Détecter les dépassements de dose patients et les tracer dans le tableau de suivi' },
  { code: 'arrets_urgence', section: SECTIONS[1], libelle: "Connaître les emplacements des arrêts d'urgence" },
  {
    code: 'evenement_significatif',
    section: SECTIONS[2],
    libelle: 'Savoir identifier un évènement significatif en radioprotection et le signaler en utilisant le protocole ESR',
  },
  { code: 'protocoles_actes', section: SECTIONS[2], libelle: "Savoir chercher les protocoles d'actes courants en cardiologie interventionnelle" },
  { code: 'tracer_depassements', section: SECTIONS[2], libelle: 'Savoir tracer les dépassements de dose dans le tableau de suivi' },
];

export const COTATIONS: readonly Cotation[] = ['A', 'E', 'N', 'NV'];

export const COTATION_LABELS: Record<Cotation, string> = {
  A: 'Acquis',
  E: 'En cours',
  N: 'Non acquis',
  NV: 'Non vu',
};

export const NON_EVALUE = 'Non évalué';
export const HABILITE = 'Habilité au poste';

/** « Non habilité au poste : n items à acquérir » (n > 0). */
export function nonHabiliteLabel(n: number): string {
  return `Non habilité au poste : ${n} item${n > 1 ? 's' : ''} à acquérir`;
}

/** Résultat d'une évaluation terminée (libellés décidés par l'utilisateur). */
export function resultatEvaluation(items: readonly { cotation: Cotation | string }[]): string {
  const n = items.filter((i) => i.cotation !== 'A').length;
  return n === 0 ? HABILITE : nonHabiliteLabel(n);
}

/** Résultat de la dernière évaluation terminée d'un travailleur (`undefined` : non évalué). */
export function resultatDerniere(derniere: EvaluationResume | undefined): string {
  if (!derniere) return NON_EVALUE;
  return derniere.non_acquis.length === 0 ? HABILITE : nonHabiliteLabel(derniere.non_acquis.length);
}

/** Cotations d'une évaluation par code (grille actuelle). */
export function cotationsParCode(ev: Pick<Evaluation, 'items'> | undefined): Record<string, Cotation> {
  const out: Record<string, Cotation> = {};
  (ev?.items ?? []).forEach((i) => {
    out[i.code] = i.cotation;
  });
  return out;
}

/** Nom du fichier PDF : « Evaluation_NOM_Prenom_AAAA-MM-JJ.pdf » (décision de l'utilisateur). */
export function nomFichierPdf(nom: string, prenom: string, dateIso: string): string {
  const propre = (s: string) =>
    s
      .normalize('NFD')
      .replace(/[\u0300-\u036f]/g, '')
      .trim()
      .replace(/[^A-Za-z0-9-]+/g, '-')
      .replace(/^-+|-+$/g, '');
  const p = propre(prenom);
  const prenomFormate = p ? p.charAt(0).toUpperCase() + p.slice(1).toLowerCase() : '';
  return ['Evaluation', propre(nom).toUpperCase(), prenomFormate, dateIso].filter(Boolean).join('_') + '.pdf';
}
