// Statut global d'un appareil — mêmes règles que la fiche appareil (AppareilFiche) :
//  - pire statut parmi la dernière vérification annuelle (+12 mois), la dernière
//    triennale (+36 mois) et les CQ non réalisés (date d'échéance) du CYCLE COURANT
//    uniquement (cf. lib/cqCycles : anciens cycles et orphelins ignorés) : ses internes,
//    et son externe s'il n'est pas réalisé (ancienne saisie), comme les compteurs du
//    tableau de bord, de la page Actions et de la barre latérale ;
//  - seuil d'alerte « à prévoir » : 3 mois (identique à la page Actions) ;
//  - « incomplet » si rien n'est en retard / à prévoir mais qu'une vérification
//    annuelle, triennale ou le CQ externe n'a jamais été saisi (fiche : « À compléter »).

import { statusFromDate } from './status';
import { verificationDeadline } from './deadlines';
import { jourIso } from './dates';
import { splitCqCycles, isRealise, type CqLike } from './cqCycles';
import type { VerificationTechnique } from '../types/domain';

export const ALERT_MONTHS = 3;

export type AppareilGlobalStatus = 'valide' | 'a_prevoir' | 'en_retard' | 'incomplet';

function latestOfType(verifs: Pick<VerificationTechnique, 'type_' | 'date_realisation'>[], type: string) {
  return verifs
    .filter(v => v.type_ === type)
    .sort((a, b) => jourIso(b.date_realisation).localeCompare(jourIso(a.date_realisation)))[0];
}

/**
 * `verifications` et `controles` doivent déjà être filtrés sur l'appareil.
 * `controles` = TOUS les CQ de l'appareil : seul le cycle courant est retenu ici.
 */
export function appareilGlobalStatus(
  verifications: Pick<VerificationTechnique, 'type_' | 'date_realisation'>[],
  controles: CqLike[],
): AppareilGlobalStatus {
  const annuelle = latestOfType(verifications, 'annuelle_interne');
  const triennale = latestOfType(verifications, 'triennale_externe');
  const annuelleStatus = statusFromDate(annuelle ? verificationDeadline(annuelle) : null, ALERT_MONTHS);
  const triennaleStatus = statusFromDate(triennale ? verificationDeadline(triennale) : null, ALERT_MONTHS);

  const { current } = splitCqCycles(controles);
  const pending = (current ? [current.externe, ...current.internes] : []).filter(c => !isRealise(c));
  const statuses = [annuelleStatus, triennaleStatus, ...pending.map(c => statusFromDate(c.date_echeance, ALERT_MONTHS))];

  if (statuses.includes('en_retard')) return 'en_retard';
  if (statuses.includes('a_prevoir')) return 'a_prevoir';

  const hasExterne = current !== null;
  if (annuelleStatus === 'non_applicable' || triennaleStatus === 'non_applicable' || !hasExterne) return 'incomplet';
  return 'valide';
}
