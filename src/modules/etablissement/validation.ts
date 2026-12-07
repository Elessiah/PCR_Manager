// Validation / normalisation partagées des coordonnées de l'établissement
// (page Établissement et modale de première configuration).
import {
  normalizeEmail,
  normalizePhone,
  normalizeSiret,
  validateCodePostal,
  validateEmail,
  validatePhone,
  validateSiret,
} from '../../lib/formats';
import { centrerDansLaVue } from '../../lib/defilement';

export const STATUTS_JURIDIQUES = [
  'SAS',
  'SA',
  'SARL',
  'EIRL',
  'SCM',
  'Association',
  'Établissement public',
];

/** Exemples affichés sous / dans les champs. */
export const ETAB_EXAMPLES = {
  denomination: 'Ex. Clinique Saint-Louis ou Cabinet de cardiologie du Parc',
  siret: 'Ex. 732 829 320 00074',
  adresse: 'Ex. 12 rue de la République',
  codePostal: 'Ex. 75015',
  ville: 'Ex. Lyon',
  telephone: 'Ex. 04 72 12 34 56',
  email: 'Ex. contact@clinique-saint-louis.fr',
  siteInternet: 'Ex. www.clinique-saint-louis.fr',
} as const;

export interface EtablissementFormValues {
  denomination: string;
  statut_juridique: string | null;
  siret: string | null;
  adresse: string | null;
  code_postal: string | null;
  ville: string | null;
  telephone: string | null;
  email: string | null;
  site_internet?: string | null;
}

export type EtablissementField =
  | 'denomination'
  | 'siret'
  | 'code_postal'
  | 'telephone'
  | 'email'
  | 'site_internet';

export type EtablissementErrors = Partial<Record<EtablissementField, string>>;

/** Ordre d'affichage : sert à placer le focus sur le premier champ en erreur. */
export const ETAB_FIELD_ORDER: EtablissementField[] = [
  'denomination',
  'siret',
  'telephone',
  'email',
  'site_internet',
  'code_postal',
];

export function validateSiteInternet(raw: string | null | undefined): string | null {
  const s = (raw ?? '').trim();
  if (!s) return null;
  if (/\s/.test(s)) return 'L\'adresse du site ne doit pas contenir d\'espace. Ex. www.clinique-saint-louis.fr.';
  if (!/^(https?:\/\/)?[^\s/]+\.[a-z]{2,}(\/.*)?$/i.test(s)) {
    return 'Adresse de site incomplète. Ex. www.clinique-saint-louis.fr.';
  }
  return null;
}

export function validateEtablissementField(
  field: EtablissementField,
  values: EtablissementFormValues,
): string | null {
  switch (field) {
    case 'denomination':
      return values.denomination.trim()
        ? null
        : 'La dénomination est obligatoire : indiquez le nom de votre établissement (ex. Clinique Saint-Louis).';
    case 'siret':
      return validateSiret(values.siret ?? '');
    case 'code_postal':
      return validateCodePostal(values.code_postal ?? '');
    case 'telephone':
      return validatePhone(values.telephone ?? '');
    case 'email':
      return validateEmail(values.email ?? '');
    case 'site_internet':
      return validateSiteInternet(values.site_internet);
  }
}

export function validateEtablissement(values: EtablissementFormValues): EtablissementErrors {
  const errors: EtablissementErrors = {};
  for (const f of ETAB_FIELD_ORDER) {
    const msg = validateEtablissementField(f, values);
    if (msg) errors[f] = msg;
  }
  return errors;
}

function clean(s: string | null | undefined): string | null {
  const t = (s ?? '').trim();
  return t ? t : null;
}

/** Normalise les valeurs avant envoi au backend (SIRET sans espace, téléphone formaté, email en minuscules…). */
export function normalizeEtablissement<T extends EtablissementFormValues>(values: T): T {
  const siret = normalizeSiret(values.siret ?? '');
  const cp = (values.code_postal ?? '').replace(/\s/g, '');
  return {
    ...values,
    denomination: values.denomination.trim(),
    statut_juridique: clean(values.statut_juridique),
    siret: siret || null,
    adresse: clean(values.adresse),
    code_postal: cp || null,
    ville: clean(values.ville),
    telephone: clean(normalizePhone(values.telephone ?? '')),
    email: clean(normalizeEmail(values.email ?? '')),
    ...(values.site_internet !== undefined ? { site_internet: clean(values.site_internet) } : {}),
  };
}

/** Place le focus sur le premier champ en erreur (les champs portent l'id `${prefix}${field}`). */
export function focusFirstError(
  errors: EtablissementErrors,
  prefix: string,
  order: EtablissementField[] = ETAB_FIELD_ORDER,
): void {
  const first = order.find(f => errors[f]);
  if (!first) return;
  const el = document.getElementById(`${prefix}${first}`);
  if (el) {
    el.focus();
    centrerDansLaVue(el);
  }
}
