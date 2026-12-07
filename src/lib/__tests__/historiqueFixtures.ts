// Jeux de données de l'historique des contrôles (lot R), partagés par les tests.
import type {
  Appareil,
  ControleQualite,
  Document,
  HistoriqueControles,
  MaintenancePreventive,
  Panne,
  VerificationTechnique,
  VtInterneGrille,
} from '../../types/domain';

export function appareil(id: number, designation: string, extra: Partial<Appareil> = {}): Appareil {
  return {
    id, etablissement_id: 1, designation, marque: 'Marque', modele: 'Modèle', numero_serie: `SN-${id}`, type_: 'Fixe',
    annee_mise_en_service: 2015, date_mise_en_service: '2015-01-01', lieu_utilisation: 'Salle', utilisation_partagee: 0,
    tension_nominale_kv: null, intensite_maximale_ma: null, created_at: '', updated_at: '', ...extra,
  };
}

export function cq(id: number, appareilId: number, type_: string, dateEcheance: string, statut: string, extra: Partial<ControleQualite> = {}): ControleQualite {
  return {
    id, appareil_id: appareilId, type_, date_realisation: statut === 'realise' ? dateEcheance : null, date_echeance: dateEcheance,
    controle_externe_id: null, organisme: null, realise_par: null, statut, observations: null, created_at: '', ...extra,
  };
}

export function vt(id: number, appareilId: number, type_: 'annuelle_interne' | 'triennale_externe', date: string, extra: Partial<VerificationTechnique> = {}): VerificationTechnique {
  return {
    id, appareil_id: appareilId, type_, date_realisation: date, realise_par: 'Technicien', organisme: type_ === 'triennale_externe' ? 'Organisme agréé' : null,
    observations: null, created_at: '', ...extra,
  };
}

export function grille(verificationId: number, appareilId: number, date: string, cotations: Array<'C' | 'NC' | 'AR'>, arFaitLe: string | null = null): VtInterneGrille {
  return {
    verification_id: verificationId, appareil_id: appareilId, date_realisation: date, intervenant: 'PCR',
    salle: 'Salle', detecteur_marque: 'D', detecteur_type: 'T', detecteur_numero: 'N', detecteur_date_etalonnage: date,
    reglage_distance: '1 m', reglage_kv: 80, reglage_ma: 2, reglage_mode: 'Scopie',
    dose_1m: 1, dose_paravent: 0, dose_poste_commande: 0, dose_salle_reveil: 0,
    items: cotations.map((c, k) => ({
      id: verificationId * 100 + k, code: ['voyants_lumineux', 'etat_installation', 'affichages'][k % 3] ?? 'voyants_lumineux', cotation: c,
      ar_fait_le: c === 'AR' ? arFaitLe : null, ar_commentaire: c === 'AR' && arFaitLe ? 'Commentaire libre' : null,
    })),
  };
}

export function panne(id: number, appareilId: number, date: string, type = 'Défaut', constat = 'Constat libre'): Panne {
  return { id, appareil_id: appareilId, type_panne: type, date_panne: date, constat, created_at: '' };
}

export function preventive(id: number, appareilId: number, date: string, intervenant: string | null = 'Fournisseur', constat: string | null = 'RAS'): MaintenancePreventive {
  return { id, appareil_id: appareilId, date_maintenance: date, constat, intervenant, created_at: '' };
}

export function document(id: number, entityType: string, entityId: number): Document {
  return { id, entity_type: entityType, entity_id: entityId, type_document: 'rapport', nom_fichier: `rapport-${id}.pdf`, chemin_relatif: `docs/${id}.pdf`, uploaded_at: '' };
}

/** Deux appareils sur plusieurs années : CQ (ancien cycle + courant), VT, pannes, préventives. */
export function donneesMultiAnnees(): HistoriqueControles {
  return {
    appareils: [appareil(1, 'Arceau A'), appareil(2, 'Mobile B')],
    controles: [
      // Ancien cycle (externe 2023) : 3 mois réalisé, 6 mois manqué, 9 mois clos.
      cq(100, 1, 'externe', '2023-01-10', 'realise', { organisme: 'Organisme CQ', observations: 'Observation libre CQ' }),
      cq(101, 1, 'partiel_interne', '2023-04-10', 'realise', { controle_externe_id: 100, realise_par: 'PCR' }),
      cq(102, 1, 'complet_interne', '2023-07-10', 'planifie', { controle_externe_id: 100 }),
      cq(103, 1, 'partiel_interne', '2023-10-10', 'planifie', { controle_externe_id: 100 }),
      // Cycle courant (externe 2023-09-01 → clôt le précédent).
      cq(200, 1, 'externe', '2023-09-01', 'realise', { organisme: 'Organisme CQ' }),
      cq(201, 1, 'partiel_interne', '2023-12-01', 'realise', { controle_externe_id: 200 }),
      cq(202, 1, 'complet_interne', '2099-03-01', 'planifie', { controle_externe_id: 200 }),
      cq(203, 1, 'partiel_interne', '2099-06-01', 'planifie', { controle_externe_id: 200 }),
    ],
    verifications: [
      vt(10, 1, 'annuelle_interne', '2025-02-01', { observations: 'Observation libre VT' }),
      vt(11, 1, 'annuelle_interne', '2024-02-01'),
      vt(12, 1, 'triennale_externe', '2022-05-01'),
      vt(20, 2, 'annuelle_interne', '2021-03-01'),
    ],
    grilles: [grille(10, 1, '2025-02-01', ['C', 'NC', 'AR']), grille(11, 1, '2024-02-01', ['C', 'AR'])],
    pannes: [panne(30, 2, '2024-06-15', 'Générateur', 'Constat libre de panne')],
    preventives: [preventive(40, 1, '2022-11-20', 'Fournisseur', 'Constat libre préventive')],
    documents: [document(1, 'verification', 12), document(2, 'panne', 30)],
  };
}
