// PDF d'une vérification technique interne saisie avec la grille (lot H), sur le modèle
// « Vérification technique de radioprotection » : en-tête établissement (logo facultatif,
// dénomination), appareil contrôlé, détecteur et réglages, doses ambiantes en µSv/h, autres
// contrôles cotés C / NC / AR, bloc « Signatures / Validations » laissé vide.

import type { Appareil, Etablissement, LogoEtablissement, VtInterneGrille } from '../../types/domain';
import { formatDateFr } from '../dates';
import { COTATIONS_VT, VT_DOSES, VT_ITEMS } from '../vtInterne';
import { buildGridPdf, type GridPdfInput } from './gridPdf';

/** Nombre à la française (« 0,25 »). */
export function nombreFr(n: number): string {
  return Number.isFinite(n) ? String(n).replace('.', ',') : '';
}

export function vtInternePdfInput(
  etablissement: Pick<Etablissement, 'denomination' | 'adresse' | 'code_postal' | 'ville'> | null | undefined,
  logo: LogoEtablissement | null | undefined,
  appareil: Pick<Appareil, 'designation' | 'marque' | 'modele' | 'numero_serie'>,
  grille: VtInterneGrille,
): GridPdfInput {
  const adresse = [etablissement?.adresse, [etablissement?.code_postal, etablissement?.ville].filter((x) => x?.trim()).join(' ')]
    .map((x) => x?.trim())
    .filter(Boolean)
    .join(', ');
  const cotations = new Map(grille.items.map((i) => [i.code, i.cotation]));
  return {
    entete: { logo: logo ?? null, ligne1: etablissement?.denomination?.trim() || 'Établissement', ligne2: adresse || null },
    titre: ['Vérification technique de radioprotection', 'Vérification technique interne'],
    bloc: {
      titre: 'Vérification et appareil contrôlé',
      champs: [
        ['Date', formatDateFr(grille.date_realisation)],
        ['Intervenant', grille.intervenant],
        ['Salle', grille.salle],
        ['Appareil', appareil.designation],
        ['Marque', appareil.marque ?? ''],
        ['Modèle', appareil.modele ?? ''],
        ['N° de série', appareil.numero_serie ?? ''],
      ],
    },
    blocsSuivants: [
      {
        titre: 'Contrôle des doses ambiantes — détecteur et réglages',
        champs: [
          ['Détecteur : marque', grille.detecteur_marque],
          ['Détecteur : type', grille.detecteur_type],
          ['Détecteur : numéro', grille.detecteur_numero],
          ["Date d'étalonnage", formatDateFr(grille.detecteur_date_etalonnage)],
          ['Distance foyer/diff.', grille.reglage_distance],
          ['Haute tension', `${nombreFr(grille.reglage_kv)} kV`],
          ['Intensité', `${nombreFr(grille.reglage_ma)} mA`],
          ['Mode', grille.reglage_mode],
        ],
      },
      {
        titre: 'Résultats (µSv/h)',
        champs: VT_DOSES.map((d): [string, string] => [d.libelle, `${nombreFr(grille[d.champ])} µSv/h`]),
      },
    ],
    legende: '',
    colonnes: COTATIONS_VT.map((c) => `${c.court} : ${c.label}`),
    sections: [
      {
        titre: 'Autres contrôles',
        lignes: VT_ITEMS.map((i) => {
          const c = cotations.get(i.code);
          const k = COTATIONS_VT.findIndex((x) => x.value === c);
          return { libelle: i.libelle, coche: k >= 0 ? k : null };
        }),
      },
    ],
    validations: { titre: 'Signatures / Validations', signataires: ['Rédacteur', "Chef d'établissement", 'Date'] },
  };
}

export function buildVtInternePdf(...args: Parameters<typeof vtInternePdfInput>): ArrayBuffer {
  return buildGridPdf(vtInternePdfInput(...args));
}
