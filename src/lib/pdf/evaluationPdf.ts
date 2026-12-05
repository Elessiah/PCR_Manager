// PDF d'une évaluation des compétences (lot F), sur le modèle du « Certificat d'habilitation au
// poste de travail » : en-tête établissement (logo facultatif, dénomination ; adresse, code
// postal, ville), travailleur (nom, prénom, date de naissance, date de début d'activité,
// fonction ; jamais le n° de sécurité sociale — décision de l'utilisateur), date de
// l'évaluation, grille cochée, validations vides.

import type { Etablissement, Evaluation, LogoEtablissement, Travailleur } from '../../types/domain';
import { formatDateFr } from '../dates';
import { fonctionLabel } from '../labels';
import { COTATIONS, COTATION_LABELS, ITEMS_GRILLE, SECTIONS, cotationsParCode } from '../evaluationGrille';
import { buildGridPdf, type GridPdfInput } from './gridPdf';

export function evaluationPdfInput(
  etablissement: Pick<Etablissement, 'denomination' | 'adresse' | 'code_postal' | 'ville'> | null | undefined,
  logo: LogoEtablissement | null | undefined,
  travailleur: Pick<Travailleur, 'nom' | 'prenom' | 'date_naissance' | 'date_debut_activite' | 'fonction'>,
  evaluation: Pick<Evaluation, 'date_evaluation' | 'items'>,
): GridPdfInput {
  const fonction = fonctionLabel(travailleur.fonction);
  const adresse = [etablissement?.adresse, [etablissement?.code_postal, etablissement?.ville].filter((x) => x?.trim()).join(' ')]
    .map((x) => x?.trim())
    .filter(Boolean)
    .join(', ');
  const cotations = cotationsParCode(evaluation);
  const date = (iso: string | null) => (iso ? formatDateFr(iso) : '');
  return {
    entete: { logo: logo ?? null, ligne1: etablissement?.denomination?.trim() || 'Établissement', ligne2: adresse || null },
    titre: [fonction ? `Certificat d'habilitation au poste de travail — ${fonction}` : "Certificat d'habilitation au poste de travail"],
    bloc: {
      titre: 'Travailleur concerné',
      champs: [
        ['Nom', travailleur.nom],
        ['Prénom', travailleur.prenom],
        ['Date de naissance', date(travailleur.date_naissance)],
        ["Date de début d'activité", date(travailleur.date_debut_activite)],
        ['Fonction', fonction ?? ''],
        ["Date de l'évaluation", date(evaluation.date_evaluation)],
      ],
    },
    legende: '',
    colonnes: COTATIONS.map((c) => `${c} : ${COTATION_LABELS[c]}`),
    sections: SECTIONS.map((titre) => ({
      titre,
      lignes: ITEMS_GRILLE.filter((i) => i.section === titre).map((i) => {
        const c = cotations[i.code];
        return { libelle: i.libelle, coche: c ? COTATIONS.indexOf(c) : null };
      }),
    })),
    validations: { titre: 'Validations (date / nom prénom / signature)', signataires: ['Travailleur', 'Formateur', 'Cardiologue référent'] },
  };
}

export function buildEvaluationPdf(...args: Parameters<typeof evaluationPdfInput>): ArrayBuffer {
  return buildGridPdf(evaluationPdfInput(...args));
}
