// Grille de vérification technique interne (lot H) : items cotés C / NC / AR, dans l'ordre du
// modèle « Vérification technique de radioprotection ». Codes identiques à CODES_ITEMS
// (src-tauri/src/commands/vt_interne.rs).

import type { CotationVt, VtInterneGrille } from '../types/domain';

export const VT_ITEMS: ReadonlyArray<{ code: string; libelle: string }> = [
  { code: 'voyants_lumineux', libelle: 'Voyants lumineux (mise sous tension et émission RX)' },
  {
    code: 'etat_installation',
    libelle: "État et fonctionnement de l'installation (générateur et accessoires), dispositifs de sécurité et d'alarmes, stabilité mécanique",
  },
  { code: 'affichages', libelle: "Affichages (consignes d'accès, zonage, signalisation source)" },
  { code: 'declencheurs', libelle: 'Déclencheur(s)' },
  { code: 'generateurs', libelle: 'État de marche des générateurs' },
  { code: 'arret_urgence', libelle: "Dispositifs de sécurité (arrêt d'urgence)" },
  { code: 'marquage_ce', libelle: 'Marquage CE sur les générateurs' },
  { code: 'porte_adjacente', libelle: 'Possibilité de fermeture de porte adjacente à la salle de soins' },
];

export const COTATIONS_VT: ReadonlyArray<{ value: CotationVt; label: string; court: string }> = [
  { value: 'C', label: 'Conforme', court: 'C' },
  { value: 'NC', label: 'Non concerné', court: 'NC' },
  { value: 'AR', label: 'À réaliser', court: 'AR' },
];

/** Libellé d'un item (code inconnu : le code lui-même). */
export function vtItemLibelle(code: string): string {
  return VT_ITEMS.find(i => i.code === code)?.libelle ?? code;
}

/** Résultats des doses ambiantes, en µSv/h. */
export const VT_DOSES: ReadonlyArray<{ champ: 'dose_1m' | 'dose_paravent' | 'dose_poste_commande' | 'dose_salle_reveil'; libelle: string }> = [
  { champ: 'dose_1m', libelle: 'À 1 m du diffuseur' },
  { champ: 'dose_paravent', libelle: '+ paravent + bas volet' },
  { champ: 'dose_poste_commande', libelle: 'Poste de commande' },
  { champ: 'dose_salle_reveil', libelle: 'Salle de réveil' },
];

/** Résumé des cotations d'une grille : « 6 C · 1 NC · 1 AR » (fiche et historique). */
export function resumeGrille(g: Pick<VtInterneGrille, 'items'>): string {
  const n = (c: CotationVt) => g.items.filter(i => i.cotation === c).length;
  return `${n('C')} C · ${n('NC')} NC · ${n('AR')} AR`;
}

/** Grille la plus récente d'un appareil (date de réalisation, puis id). */
export function derniereGrille(grilles: VtInterneGrille[], appareilId: number): VtInterneGrille | undefined {
  return grilles
    .filter(g => g.appareil_id === appareilId)
    .sort((a, b) => b.date_realisation.localeCompare(a.date_realisation) || b.verification_id - a.verification_id)[0];
}

/** Intervenants déjà saisis (suggestions), sans doublon (casse et blancs ignorés), par ordre alphabétique. */
export function suggestionsUniques(valeurs: Array<string | null | undefined>): string[] {
  const vus = new Map<string, string>();
  for (const v of valeurs) {
    const t = (v ?? '').trim().replace(/\s+/g, ' ');
    if (!t) continue;
    const cle = t.toLocaleLowerCase('fr');
    if (!vus.has(cle)) vus.set(cle, t);
  }
  return [...vus.values()].sort((a, b) => a.localeCompare(b, 'fr', { sensitivity: 'base' }));
}

/** Nom du PDF : « VT_interne_<appareil>_AAAA-MM-JJ.pdf », sans caractère risqué (nettoyé aussi côté Rust). */
export function nomFichierVtPdf(designation: string, dateIso: string): string {
  const propre = designation
    .normalize('NFD')
    .replace(/[̀-ͯ]/g, '')
    .replace(/[^A-Za-z0-9_-]+/g, '_')
    .replace(/^_+|_+$/g, '')
    .slice(0, 80) || 'appareil';
  return `VT_interne_${propre}_${dateIso.slice(0, 10)}.pdf`;
}
