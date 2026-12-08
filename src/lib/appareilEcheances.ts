// Échéances et actions d'un appareil (lot H) : source UNIQUE du tableau de bord, de la page
// Actions, de la barre latérale, de la cloche, de la liste et de la fiche appareil.
//
//  - VT interne : dernière + 1 an ; sans VT interne, mise en service + 1 an ; rappel réglable
//    (défaut 1 mois).
//  - VT externe : dernière + 3 ans ; à défaut, mise en service + 3 ans ; rappel défaut 3 mois.
//  - Contrôle qualité EN CHAÎNE (cycle courant, cf. cqCycles) : 1ᵉʳ interne = CQ externe + 3 mois,
//    chaque interne suivant = réalisation du précédent + 3 mois (à défaut dernière réalisation
//    + 3 × k mois, sans dérive de fin de mois) ; CQ
//    externe suivant = réalisation de l'interne à 9 mois + 3 mois, à défaut CQ externe + 12 mois.
//    Sans aucun CQ : 1ᵉʳ CQ externe = mise en service + 12 mois. Rappel défaut 2 mois.
//  - Éléments « À réaliser » (AR) de la dernière VT interne, non marqués faits : « À prévoir »
//    (orange), sans échéance, jamais dans la cloche.
//  - « Rapport manquant » : contrôle réalisé, VT (saisie simple), panne ou préventive sans PDF.
//    Sans effet sur le statut de l'appareil.

import { useMemo } from 'react';
import { useQuery } from '@tanstack/react-query';
import { api } from './api';
import { addMonthsIso, formatDateFr, jourIso } from './dates';
import { statusFromDate, type StatusColor } from './status';
import { jourDeTri } from './deadlines';
import { CQ_PAS_MOIS, dateSaisie, echeancesInternesEnChaine, externeDate, interneLabel, isRealise, splitCqCycles, type CqCycle, type CqLike } from './cqCycles';
import { vtItemLibelle } from './vtInterne';
import { useAlertDelayConfig, type AlertDelayConfig } from './alertDelays';
import type {
  Appareil,
  ControleQualite,
  Document,
  MaintenancePreventive,
  Panne,
  VerificationTechnique,
  VtInterneGrille,
} from '../types/domain';
import { useEtablissementId } from '../context/EtablissementActifContext';

/** Délais de rappel par défaut (mois), mêmes valeurs que schema.sql (habilitation_config). */
export const DEFAULT_APPAREIL_DELAYS = { controle_qualite: 2, vt_interne: 1, vt_externe: 3 } as const;
export type AppareilDelaiItem = keyof typeof DEFAULT_APPAREIL_DELAYS;
export const APPAREIL_DELAI_ITEMS: readonly AppareilDelaiItem[] = ['controle_qualite', 'vt_interne', 'vt_externe'];

/** Délai de rappel (mois) configuré pour l'établissement, à défaut la valeur par défaut. */
export function appareilAlertDelay(item: AppareilDelaiItem, config: AlertDelayConfig | null | undefined): number {
  const v = config?.[item];
  return typeof v === 'number' && v > 0 ? v : DEFAULT_APPAREIL_DELAYS[item];
}

export const VT_INTERNE_MOIS = 12;
export const VT_EXTERNE_MOIS = 36;
export { CQ_PAS_MOIS };
export const CQ_CYCLE_MOIS = 12;

export type EcheanceKind = 'vt_interne' | 'vt_externe' | 'cq_interne' | 'cq_externe' | 'ar' | 'rapport_manquant';

export interface AppareilEcheance {
  id: string;
  appareilId: number;
  kind: EcheanceKind;
  /** Catégorie des pages Actions / tableau de bord. */
  categorie: 'verification' | 'controle' | 'rapport';
  libelle: string;
  /** null : jamais saisi (« Non renseigné »), AR ou rapport manquant. */
  deadline: string | null;
  alertMonths: number;
  status: StatusColor;
  /** Item de grille (AR) : « Marquer comme fait ». */
  itemId?: number;
  /** CQ concerné (interne / externe en attente). */
  controleId?: number;
  /** Date de la VT interne de l'item AR (borne basse de « Marquer comme fait »). */
  depuis?: string;
  /** Élément jamais réalisé (aucune VT de ce type, aucun CQ de ce type réalisé) : le statut
   *  global de l'appareil est « À venir », pas « Valide » (décision du 07/12/2026). Sans effet
   *  sur l'échéance, son statut et la page Actions. */
  jamaisFait?: boolean;
}

export interface DonneesAppareils {
  verifications: VerificationTechnique[];
  controles: ControleQualite[];
  grilles: VtInterneGrille[];
  documents: Document[];
  pannes: Panne[];
  preventives: MaintenancePreventive[];
}

function plus(iso: string | null | undefined, mois: number): string | null {
  const j = iso ? jourIso(iso) : '';
  return j ? addMonthsIso(j, mois) : null;
}

/** Dernière vérification d'un type (jour lisible le plus récent, puis id). */
export function derniereVerification<V extends Pick<VerificationTechnique, 'id' | 'type_' | 'date_realisation'>>(
  verifications: V[],
  type: string,
): V | undefined {
  return verifications
    .filter(v => v.type_ === type)
    .sort((a, b) => jourDeTri(b.date_realisation).localeCompare(jourDeTri(a.date_realisation)) || b.id - a.id)[0];
}

/** Échéance d'une VT : dernière + période ; sans VT, mise en service + période ; sinon null. */
export function echeanceVt(
  verifications: Pick<VerificationTechnique, 'id' | 'type_' | 'date_realisation'>[],
  type: 'annuelle_interne' | 'triennale_externe',
  miseEnService: string | null | undefined,
): { derniere: string | null; deadline: string | null } {
  const mois = type === 'annuelle_interne' ? VT_INTERNE_MOIS : VT_EXTERNE_MOIS;
  const d = derniereVerification(verifications, type);
  if (d) return { derniere: jourIso(d.date_realisation) || null, deadline: plus(d.date_realisation, mois) };
  return { derniere: null, deadline: plus(miseEnService, mois) };
}

export interface ChaineCq {
  /** Échéance calculée de chaque interne du cycle (id → AAAA-MM-JJ). */
  internes: Map<number, string>;
  /** Échéance du CQ externe suivant ; null si l'externe du cycle n'est pas réalisé. */
  prochainExterne: string | null;
}

/** Échéances en chaîne d'un cycle CQ (voir l'en-tête). */
export function chaineCq<T extends CqLike>(cycle: CqCycle<T> | null | undefined): ChaineCq {
  const internes = echeancesInternesEnChaine(cycle);
  if (!cycle) return { internes, prochainExterne: null };
  if (!isRealise(cycle.externe)) return { internes, prochainExterne: null };
  const neufMois = cycle.internes.length >= 3 ? cycle.internes[2] : undefined;
  const realiseNeuf = neufMois ? dateSaisie(neufMois.date_realisation) : null;
  const prochainExterne = realiseNeuf
    ? addMonthsIso(realiseNeuf, CQ_PAS_MOIS)
    : addMonthsIso(externeDate(cycle.externe), CQ_CYCLE_MOIS);
  return { internes, prochainExterne };
}

const LIBELLE_VT = { annuelle_interne: 'Vérification technique interne', triennale_externe: 'Vérification technique externe' } as const;

/** Libellé court d'une entité à rapport (« Rapport manquant : … »). */
function libelleRapport(quoi: string, date: string | null | undefined, avantDate = 'du'): string {
  const d = dateSaisie(date);
  return `Rapport manquant : ${quoi}${d ? ` ${avantDate} ${formatDateFr(d)}` : ''}`;
}

/**
 * Échéances et actions d'UN appareil. Les listes peuvent contenir les données de tous les
 * appareils : elles sont filtrées ici.
 */
export function appareilEcheances(
  appareil: Pick<Appareil, 'id' | 'designation'> & { date_mise_en_service?: string | null },
  donnees: DonneesAppareils,
  config: AlertDelayConfig | null | undefined,
): AppareilEcheance[] {
  const id = appareil.id;
  const out: AppareilEcheance[] = [];
  const verifs = donnees.verifications.filter(v => v.appareil_id === id);
  const controles = donnees.controles.filter(c => c.appareil_id === id);
  const mes = appareil.date_mise_en_service ?? null;

  const push = (e: Omit<AppareilEcheance, 'status' | 'appareilId'> & { status?: StatusColor }) => {
    const { jamaisFait, ...reste } = e;
    // `jamaisFait` seulement quand il est vrai (les autres échéances restent inchangées).
    out.push({ ...reste, appareilId: id, status: e.status ?? statusFromDate(e.deadline, e.alertMonths), ...(jamaisFait ? { jamaisFait: true } : {}) });
  };
  /** Aucun CQ de ce type n'a jamais été réalisé pour cet appareil. */
  const cqJamaisFait = (type: string) => !controles.some(c => c.type_ === type && isRealise(c));

  // Vérifications techniques.
  (['annuelle_interne', 'triennale_externe'] as const).forEach((type) => {
    const { deadline } = echeanceVt(verifs, type, mes);
    const item = type === 'annuelle_interne' ? 'vt_interne' : 'vt_externe';
    // Comme pour les CQ (`isRealise`) : une VT sans date lisible ne compte pas comme réalisée.
    const jamaisFait = !verifs.some(v => v.type_ === type && jourIso(v.date_realisation) !== '');
    push({ id: `${item}-${id}`, kind: item, categorie: 'verification', libelle: LIBELLE_VT[type], deadline, alertMonths: appareilAlertDelay(item, config), jamaisFait });
  });

  // Contrôle qualité en chaîne (cycle courant seulement).
  const delaiCq = appareilAlertDelay('controle_qualite', config);
  const { current } = splitCqCycles(controles);
  if (current) {
    const chaine = chaineCq(current);
    if (!isRealise(current.externe)) {
      push({ id: `cq-${current.externe.id}`, kind: 'cq_externe', categorie: 'controle', libelle: 'Contrôle qualité externe', deadline: jourIso(current.externe.date_echeance) || null, alertMonths: delaiCq, controleId: current.externe.id, jamaisFait: cqJamaisFait('externe') });
    }
    for (const i of current.internes) {
      if (isRealise(i)) continue;
      push({ id: `cq-${i.id}`, kind: 'cq_interne', categorie: 'controle', libelle: interneLabel(i, current), deadline: chaine.internes.get(i.id) ?? null, alertMonths: delaiCq, controleId: i.id, jamaisFait: cqJamaisFait(i.type_) });
    }
    if (chaine.prochainExterne) {
      push({ id: `cq_externe_suivant-${id}`, kind: 'cq_externe', categorie: 'controle', libelle: 'Contrôle qualité externe', deadline: chaine.prochainExterne, alertMonths: delaiCq, jamaisFait: cqJamaisFait('externe') });
    }
  } else {
    // Aucun CQ saisi : premier externe à la mise en service + 12 mois, sinon « Non renseigné »
    // (comme les VT sans date de mise en service).
    push({ id: `cq_externe_suivant-${id}`, kind: 'cq_externe', categorie: 'controle', libelle: 'Contrôle qualité externe', deadline: mes ? plus(mes, CQ_CYCLE_MOIS) : null, alertMonths: delaiCq, jamaisFait: true });
  }

  // Éléments « À réaliser » de la dernière VT interne (une VT interne suivante les clôt).
  const derniereInterne = derniereVerification(verifs, 'annuelle_interne');
  const grille = derniereInterne ? donnees.grilles.find(g => g.verification_id === derniereInterne.id) : undefined;
  grille?.items.forEach((it) => {
    if (it.cotation !== 'AR' || it.ar_fait_le) return;
    push({
      id: `ar-${it.id}`,
      kind: 'ar',
      categorie: 'verification',
      libelle: `À réaliser : ${vtItemLibelle(it.code)} — ${appareil.designation}`,
      deadline: null,
      alertMonths: 0,
      status: 'a_prevoir',
      itemId: it.id,
      depuis: jourIso(grille.date_realisation),
    });
  });

  // Rapports manquants (sans effet sur le statut).
  const aUnRapport = new Set(donnees.documents.map(d => `${d.entity_type}:${d.entity_id}`));
  const grilleDe = new Set(donnees.grilles.map(g => g.verification_id));
  const manquant = (entite: string, entiteId: number, quoi: string, date: string | null | undefined, categorie: AppareilEcheance['categorie'], avantDate = 'du') => {
    if (aUnRapport.has(`${entite}:${entiteId}`)) return;
    push({ id: `rapport-${entite}-${entiteId}`, kind: 'rapport_manquant', categorie, libelle: libelleRapport(quoi, date, avantDate), deadline: null, alertMonths: 0, status: 'non_applicable' });
  };
  verifs.forEach((v) => {
    if (grilleDe.has(v.id)) return;
    manquant('verification', v.id, v.type_ === 'annuelle_interne' ? 'VT interne' : 'VT externe', v.date_realisation, 'rapport');
  });
  controles.forEach((c) => {
    if (!isRealise(c)) return;
    manquant('controle_qualite', c.id, c.type_ === 'externe' ? 'CQ externe' : 'CQ interne', c.date_realisation, 'rapport');
  });
  donnees.pannes.filter(p => p.appareil_id === id).forEach(p => manquant('panne', p.id, `panne « ${p.type_panne} »`, p.date_panne, 'rapport', 'réparée le'));
  donnees.preventives.filter(p => p.appareil_id === id).forEach(p => manquant('preventive', p.id, 'maintenance préventive', p.date_maintenance, 'rapport'));

  return out;
}

/** Adresse de la fiche appareil, sur l'onglet qui porte l'échéance (contrôles ou maintenances). */
export function urlFicheAppareil(appareilId: number, echeanceId?: string): string {
  const maintenance = echeanceId?.startsWith('rapport-panne-') || echeanceId?.startsWith('rapport-preventive-');
  return `/appareils/${appareilId}?onglet=${maintenance ? 'maintenances' : 'controles'}`;
}

export type AppareilGlobalStatus = 'valide' | 'a_venir' | 'a_prevoir' | 'en_retard' | 'incomplet';

/** Libellés du statut global (fiche, tableau de bord, liste). */
export const LIBELLE_STATUT_GLOBAL: Record<AppareilGlobalStatus, string> = {
  en_retard: 'En retard',
  a_prevoir: 'À prévoir',
  incomplet: 'À compléter',
  a_venir: 'À venir',
  valide: 'À jour',
};

/** Échéance « Non renseigné » : VT ou CQ (externe ou interne) dont la date ne peut pas être calculée
 *  (jamais saisi, sans date de mise en service ; CQ interne dont la date reste à compléter). Même règle
 *  que la colonne CQ de la liste : le statut global et la liste disent « À compléter » ensemble. */
export function echeanceInconnue(e: AppareilEcheance): boolean {
  return (e.kind === 'vt_interne' || e.kind === 'vt_externe' || e.kind === 'cq_externe' || e.kind === 'cq_interne') && e.status === 'non_applicable';
}

/** Priorité d'un ensemble d'échéances (décision du 07/12/2026), de la plus forte à la plus faible :
 *  1. « En retard » ; 2. « À prévoir » (échéance proche, AR ouvert) ;
 *  3. « Incomplet » : une échéance ne peut pas être calculée (jamais fait ET sans date de mise en
 *     service, statut `non_applicable`) ;
 *  4. « À venir » : un élément n'a jamais été fait, et rien d'autre n'est dû ni incalculable
 *     (échéance lointaine) ;
 *  5. « Valide » : tout a été fait au moins une fois et rien n'est dû. */
export function prioriteEcheances(
  utiles: AppareilEcheance[],
  inconnue: (e: AppareilEcheance) => boolean = echeanceInconnue,
): Exclude<AppareilGlobalStatus, 'incomplet'> | 'non_renseigne' {
  const statuts = utiles.map(e => e.status);
  if (statuts.includes('en_retard')) return 'en_retard';
  if (statuts.includes('a_prevoir')) return 'a_prevoir';
  if (utiles.some(inconnue)) return 'non_renseigne';
  if (utiles.some(e => e.jamaisFait)) return 'a_venir';
  return 'valide';
}

/** Statut de l'appareil : VT interne, VT externe, cycle CQ (CQ externe suivant compris) et AR ouverts. */
export function statutAppareil(echeances: AppareilEcheance[]): AppareilGlobalStatus {
  const utiles = echeances.filter(e => e.kind !== 'rapport_manquant');
  const p = prioriteEcheances(utiles);
  if (p === 'en_retard' || p === 'a_prevoir') return p;
  const sansCq = !utiles.some(e => e.kind === 'cq_externe' || e.kind === 'cq_interne');
  if (sansCq || p === 'non_renseigne') return 'incomplet';
  return p;
}

/** Éléments jamais réalisés (libellés, sans doublon) : info-bulle du statut « À venir ». */
export function elementsJamaisFaits(echeances: AppareilEcheance[]): string[] {
  const libelles: string[] = [];
  for (const e of echeances) {
    if (!e.jamaisFait || e.kind === 'rapport_manquant') continue;
    const l = e.kind === 'cq_interne' ? e.libelle.replace(/ \(.*\)$/, '') : e.libelle;
    if (libelles.indexOf(l) < 0) libelles.push(l);
  }
  return libelles;
}

/** Actions à faire : en retard, à prévoir, jamais saisi, AR ouverts, rapports manquants. */
export function estAction(e: AppareilEcheance): boolean {
  return e.status === 'en_retard' || e.status === 'a_prevoir' || e.status === 'non_applicable';
}

/** Charge toutes les données utiles aux échéances des appareils (caches partagés). */
export function useDonneesAppareils(): DonneesAppareils & { isLoading: boolean } {
  const etablissementId = useEtablissementId();
  const verifications = useQuery({ queryKey: ['verifications', etablissementId], queryFn: () => api.verification.list(etablissementId) });
  const controles = useQuery({ queryKey: ['controles', etablissementId], queryFn: () => api.controleQualite.list(etablissementId) });
  const grilles = useQuery({ queryKey: ['vtGrilles', etablissementId], queryFn: () => api.vtInterne.list(etablissementId) });
  const documents = useQuery({ queryKey: ['documents', etablissementId], queryFn: () => api.document.list(etablissementId) });
  const pannes = useQuery({ queryKey: ['pannes', etablissementId], queryFn: () => api.panne.list(etablissementId) });
  const preventives = useQuery({ queryKey: ['preventives', etablissementId], queryFn: () => api.preventive.list(etablissementId) });
  const arr = <T,>(d: T[] | null | undefined): T[] => (Array.isArray(d) ? d : []);
  return {
    verifications: arr(verifications.data),
    controles: arr(controles.data),
    grilles: arr(grilles.data),
    documents: arr(documents.data),
    pannes: arr(pannes.data),
    preventives: arr(preventives.data),
    // Toutes les sources : sans les grilles ou les documents, des actions AR ou « Rapport
    // manquant » apparaîtraient puis disparaîtraient au premier chargement.
    isLoading: [verifications, controles, grilles, documents, pannes, preventives].some(q => q.isLoading),
  };
}

/** Échéances de chaque appareil (id → liste), avec les délais configurés. */
export function useAppareilsEcheances(
  appareils: Array<Pick<Appareil, 'id' | 'designation'> & { date_mise_en_service?: string | null }>,
  jour?: string,
): Map<number, AppareilEcheance[]> {
  const donnees = useDonneesAppareils();
  const config = useAlertDelayConfig();
  const { verifications, controles, grilles, documents, pannes, preventives } = donnees;
  return useMemo(() => {
    const d = { verifications, controles, grilles, documents, pannes, preventives };
    return new Map((Array.isArray(appareils) ? appareils : []).map(a => [a.id, appareilEcheances(a, d, config)]));
  }, [appareils, verifications, controles, grilles, documents, pannes, preventives, config, jour]); // eslint-disable-line react-hooks/exhaustive-deps
}
