/**
 * Tests E2E — Statuts des badges par item dans l'onglet Habilitation
 *
 * Date de référence : 2026-05-27 (vi.setSystemTime) → résultats déterministes.
 *
 * Règles métier testées :
 *  - Chaque item daté affiche "En retard" / "À prévoir" / "À jour" / "Non renseigné"
 *    selon la date de validation et les seuils réglementaires.
 *  - Les dosimétries passive / opérationnelle n'ont pas d'échéance :
 *    "Inscrit" (avec date d'inscription et numéro) ou "Non inscrit".
 *  - Items "Non renseigné" (date null) ignorés si d'autres items ont un statut daté.
 *  - Si TOUS les items sont null → tous affichent "Non renseigné".
 *  - "En retard" est prioritaire sur "À prévoir".
 *
 * Seuils d'alerte par item :
 *   Formation RP travailleurs → date + 3 ans, alertMonths = 1
 *   Formation RP patients     → date + 7 ans, alertMonths = 1
 *   Visite médicale           → date péremption, alertMonths = 3
 */

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { renderWithProviders, screen } from '../../../test/test-utils'
import userEvent from '@testing-library/user-event'
import { invoke } from '@tauri-apps/api/core'
import TravailleurFiche from '../TravailleurFiche'
import type { Travailleur, Habilitation, HabilitationStatus } from '../../../types/domain'

// ── Date de référence ────────────────────────────────────────────────────────
// 2026-05-27 → seuils d'alerte (1 mois) : jusqu'au 2026-06-27
//              seuil visite médicale (3 mois) : jusqu'au 2026-08-27
const FIXED_DATE = new Date('2026-05-27T00:00:00')

// ── Travailleur de test ──────────────────────────────────────────────────────
const mockTravailleur: Travailleur = {
  id: 1,
  etablissement_id: 1,
  nom: 'Bernard',
  prenom: 'Alice',
  sexe: 'F',
  date_naissance: '1985-03-15',
  lieu_naissance: 'Lyon',
  pays_naissance: 'France',
  fonction: 'Radiologiste',
  date_debut_activite: '2015-01-01',
  categorie_reglementaire: 'A',
  numero_adeli_rpps: '99999999',
  email: 'alice@example.com',
  telephone: null,
  numero_securite_sociale: null,
  numero_porteur_dosimetrie_passive: null,
  numero_suivi_medical: null,
  numero_dosimetrie_operationnelle: null,
  created_at: '2025-01-01T00:00:00Z',
  updated_at: '2025-01-01T00:00:00Z',
}

const baseHab: Habilitation = {
  id: 1,
  travailleur_id: 1,
  dosimetrie_passive_date: null,
  dosimetrie_operationnelle_date: null,
  formation_rp_travailleurs_date: null,
  formation_rp_patients_date: null,
  visite_medicale_date: null,
  visite_medicale_date_peremption: null,
  visite_medicale_duree_mois: null,
  updated_at: '2025-01-01T00:00:00Z',
  delai_alerte_dosimetrie_passive: null,
  delai_alerte_dosimetrie_op: null,
  delai_alerte_formation_rp_trav: null,
  delai_alerte_formation_rp_pat: null,
  delai_alerte_visite_med: null,
}

// ── Helpers ──────────────────────────────────────────────────────────────────

function setupMocks(habOverrides: Partial<Habilitation>, habStatus: HabilitationStatus = {
  statut: 'non_validee',
  details: { formation_rp_ok: false, formation_rp_patients_ok: false, dosimetries_ok: false, competences_ok: false, visite_med_ok: false },
}, travOverrides: Partial<Travailleur> = {}) {
  vi.mocked(invoke).mockImplementation(async (cmd) => {
    switch (cmd) {
      case 'travailleur_get':
        return { ...mockTravailleur, ...travOverrides }
      case 'habilitation_compute':
        return habStatus
      case 'habilitation_get_for_travailleur':
        return { ...baseHab, ...habOverrides }
      case 'competence_list':
        return []
      case 'competence_general_get_for_travailleur':
        return []
      case 'competence_get_for_travailleur':
        return []
      case 'appareil_list':
        return []
      case 'travailleur_appareil_list':
        return []
      case 'habilitation_config_get':
        return []
      default:
        return null
    }
  })
}

// Statut backend réaliste quand au moins un critère est rempli (item à jour ou à prévoir,
// dosimétries inscrites) : l'en-tête montre alors l'item le plus urgent.
const PARTIELLE: HabilitationStatus = {
  statut: 'partielle',
  details: { formation_rp_ok: false, formation_rp_patients_ok: false, dosimetries_ok: true, competences_ok: false, visite_med_ok: false },
}

async function openHabilitationTab() {
  const user = userEvent.setup()
  renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })
  const buttons = await screen.findAllByRole('button')
  const habTab = buttons.find(b => b.textContent?.includes('Habilitation'))
  if (habTab) await user.click(habTab)
  await screen.findByText("Items d'habilitation")
}

// ── Tests ────────────────────────────────────────────────────────────────────

describe('HabilitationTab — statuts des badges par item', () => {

  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    vi.setSystemTime(FIXED_DATE)
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  // ── Scénario 1 : items datés EN RETARD, dosimétries inscrites ──────────────
  describe('Scénario 1 : items datés "En retard", dosimétries inscrites', () => {
    beforeEach(() => {
      setupMocks({
        // Dosimétries : inscrites, sans échéance (même une inscription ancienne)
        dosimetrie_passive_date: '2018-04-01',
        dosimetrie_operationnelle_date: '2018-04-01',
        // formation RP travailleurs : date + 3 ans = 2025-04-01 → en_retard
        formation_rp_travailleurs_date: '2022-04-01',
        // formation RP patients : date + 7 ans = 2025-04-01 → en_retard
        formation_rp_patients_date: '2018-04-01',
        // visite médicale : péremption directe passée → en_retard
        visite_medicale_date_peremption: '2026-04-01',
      }, PARTIELLE)
    })

    it("3 badges \"En retard\" (+ 1 récapitulatif dans l'en-tête) et 2 badges \"Inscrit\"", async () => {
      await openHabilitationTab()
      expect(screen.getAllByText('En retard')).toHaveLength(4)
      expect(screen.getAllByText('Inscrit')).toHaveLength(2)
    })

    it('les badges "En retard" ont la classe danger (bg-dangerBg)', async () => {
      await openHabilitationTab()
      screen.getAllByText('En retard').forEach(badge =>
        expect(badge.closest('span')).toHaveClass('bg-dangerBg')
      )
    })

    it("une inscription ancienne à la dosimétrie n'est jamais \"En retard\" ni \"À prévoir\"", async () => {
      await openHabilitationTab()
      expect(screen.queryByText('À prévoir')).toBeNull()
      expect(screen.queryByText('À jour')).toBeNull()
      expect(screen.queryByText('Non renseigné')).toBeNull()
      expect(screen.queryByText('Non inscrit')).toBeNull()
    })
  })

  // ── Scénario 2 : items datés À PRÉVOIR ──────────────────────────────────
  describe("Scénario 2 : items datés \"À prévoir\" (dans la fenêtre d'alerte)", () => {
    beforeEach(() => {
      setupMocks({
        // inscription il y a ~2 ans : autrefois « à prévoir », désormais simplement inscrite
        dosimetrie_passive_date: '2024-06-01',
        dosimetrie_operationnelle_date: '2024-06-01',
        formation_rp_travailleurs_date: '2023-06-01',
        formation_rp_patients_date: '2019-06-01',
        // péremption 2026-07-01 ≤ 2026-08-27 (today + 3 mois) → a_prevoir
        visite_medicale_date_peremption: '2026-07-01',
      }, PARTIELLE)
    })

    it("3 badges \"À prévoir\" (+ 1 récapitulatif dans l'en-tête) et 2 badges \"Inscrit\"", async () => {
      await openHabilitationTab()
      expect(screen.getAllByText('À prévoir')).toHaveLength(4)
      expect(screen.getAllByText('Inscrit')).toHaveLength(2)
    })

    it('les badges "À prévoir" ont la classe warn (bg-warnBg)', async () => {
      await openHabilitationTab()
      screen.getAllByText('À prévoir').forEach(badge =>
        expect(badge.closest('span')).toHaveClass('bg-warnBg')
      )
    })

    it('aucun badge "En retard" n\'est présent', async () => {
      await openHabilitationTab()
      expect(screen.queryByText('En retard')).toBeNull()
    })
  })

  // ── Scénario 3 : tous les items À JOUR / inscrits ────────────────────────
  describe('Scénario 3 : items datés "À jour", dosimétries inscrites', () => {
    beforeEach(() => {
      setupMocks({
        dosimetrie_passive_date: '2025-01-01',
        dosimetrie_operationnelle_date: '2025-01-01',
        formation_rp_travailleurs_date: '2024-08-01',
        formation_rp_patients_date: '2020-08-01',
        visite_medicale_date_peremption: '2027-01-01',
      }, {
        statut: 'validee',
        details: { formation_rp_ok: true, formation_rp_patients_ok: true, dosimetries_ok: true, competences_ok: true, visite_med_ok: true },
      })
    })

    it("3 badges \"À jour\" (+ 1 récapitulatif dans l'en-tête) et 2 badges \"Inscrit\"", async () => {
      await openHabilitationTab()
      expect(screen.getAllByText('À jour')).toHaveLength(4)
      expect(screen.getAllByText('Inscrit')).toHaveLength(2)
    })

    it('les badges "À jour" et "Inscrit" ont la classe ok (bg-okBg)', async () => {
      await openHabilitationTab()
      ;[...screen.getAllByText('À jour'), ...screen.getAllByText('Inscrit')].forEach(badge =>
        expect(badge.closest('span')).toHaveClass('bg-okBg')
      )
    })
  })

  // ── Scénario 4 : TOUTES les dates null ───────────────────────────────────
  describe('Scénario 4 : toutes les dates null', () => {
    beforeEach(() => {
      setupMocks({})
    })

    it("3 badges \"Non renseigné\" (+ 1 dans l'en-tête) et 2 badges \"Non inscrit\"", async () => {
      await openHabilitationTab()
      expect(screen.getAllByText('Non renseigné')).toHaveLength(4)
      expect(screen.getAllByText('Non inscrit')).toHaveLength(2)
    })

    it('aucun badge "En retard" ou "À prévoir" n\'est présent', async () => {
      await openHabilitationTab()
      expect(screen.queryByText('En retard')).toBeNull()
      expect(screen.queryByText('À prévoir')).toBeNull()
    })

    it('les dosimétries invitent à inscrire le travailleur', async () => {
      await openHabilitationTab()
      expect(screen.getAllByText('Non inscrit — cliquez pour inscrire')).toHaveLength(2)
    })
  })

  // ── Scénario 5 : 1 item en retard, autres null ────────────────────────────
  describe('Scénario 5 : 1 item en retard, les autres null', () => {
    beforeEach(() => {
      setupMocks({
        formation_rp_travailleurs_date: '2022-04-01', // deadline 2025-04-01 → en_retard
      })
    })

    // Aucun critère rempli (backend « non_validee ») : l'en-tête suit la liste des travailleurs.
    it("affiche 1 badge 'En retard', l'en-tête 'Non validée', 2 'Non renseigné' et 2 'Non inscrit'", async () => {
      await openHabilitationTab()
      expect(screen.getAllByText('En retard')).toHaveLength(1)
      expect(screen.getByText('Non validée').closest('span')).toHaveClass('bg-dangerBg')
      expect(screen.getAllByText('Non renseigné')).toHaveLength(2)
      expect(screen.getAllByText('Non inscrit')).toHaveLength(2)
    })
  })

  describe('Scénario 6 : 1 item à prévoir, les autres null', () => {
    beforeEach(() => {
      setupMocks({
        formation_rp_travailleurs_date: '2023-06-01', // deadline 2026-06-01 → a_prevoir
      }, PARTIELLE)
    })

    it('affiche 1 badge "À prévoir" (+ en-tête), 2 "Non renseigné" et 2 "Non inscrit"', async () => {
      await openHabilitationTab()
      expect(screen.getAllByText('À prévoir')).toHaveLength(2)
      expect(screen.getAllByText('Non renseigné')).toHaveLength(2)
      expect(screen.getAllByText('Non inscrit')).toHaveLength(2)
    })
  })

  // ── Scénario 7 : mix ───────────────────────────────────────────────────────
  describe('Scénario 7 : mix — "En retard" prioritaire sur "À prévoir"', () => {
    beforeEach(() => {
      setupMocks({
        dosimetrie_passive_date: '2024-04-01',        // inscrite
        formation_rp_travailleurs_date: '2022-04-01', // deadline 2025-04-01 → en_retard
        formation_rp_patients_date: '2019-06-01',     // deadline 2026-06-01 → a_prevoir
        // dosimétrie opérationnelle et visite médicale restent null
      }, PARTIELLE)
    })

    it('affiche 1 "En retard" (+ en-tête), 1 "À prévoir", 1 "Non renseigné", 1 "Inscrit", 1 "Non inscrit"', async () => {
      await openHabilitationTab()
      expect(screen.getAllByText('En retard')).toHaveLength(2)
      expect(screen.getAllByText('À prévoir')).toHaveLength(1)
      expect(screen.getAllByText('Non renseigné')).toHaveLength(1)
      expect(screen.getAllByText('Inscrit')).toHaveLength(1)
      expect(screen.getAllByText('Non inscrit')).toHaveLength(1)
    })
  })

  // ── Scénario 10 : seules les dosimétries sont inscrites ──────────────────
  describe('Scénario 10 : seules les dosimétries sont inscrites, avec numéros', () => {
    beforeEach(() => {
      setupMocks({
        dosimetrie_passive_date: '2024-04-01',
        dosimetrie_operationnelle_date: '2025-02-15',
      }, undefined, {
        numero_porteur_dosimetrie_passive: 'P-123',
        numero_dosimetrie_operationnelle: 'OP-456',
      })
    })

    it("affiche la date d'inscription en JJ/MM/AAAA et le numéro de chaque dosimétrie", async () => {
      await openHabilitationTab()
      expect(screen.getByText('Inscrit le 01/04/2024 · N° P-123')).toBeInTheDocument()
      expect(screen.getByText('Inscrit le 15/02/2025 · N° OP-456')).toBeInTheDocument()
    })

    it("une inscription n'expire pas : aucun badge \"En retard\" ni \"À prévoir\"", async () => {
      await openHabilitationTab()
      expect(screen.queryByText('En retard')).toBeNull()
      expect(screen.queryByText('À prévoir')).toBeNull()
    })
  })

  describe('Scénario 11 : dosimétrie inscrite sans numéro', () => {
    beforeEach(() => {
      setupMocks({ dosimetrie_passive_date: '2024-04-01' })
    })

    it('signale que le numéro n\'est pas renseigné', async () => {
      await openHabilitationTab()
      expect(screen.getByText('Inscrit le 01/04/2024 · numéro non renseigné')).toBeInTheDocument()
    })
  })

  // ── Scénario 9 : dates à jour mais competences_ok = false ───────────────
  describe('Scénario 9 : dates à jour mais compétences non validées → badge "Partielle"', () => {
    beforeEach(() => {
      setupMocks({
        dosimetrie_passive_date: '2025-01-01',
        dosimetrie_operationnelle_date: '2025-01-01',
        formation_rp_travailleurs_date: '2024-08-01',
        formation_rp_patients_date: '2020-08-01',
        visite_medicale_date_peremption: '2027-01-01',
      }, {
        statut: 'partielle',
        details: { formation_rp_ok: true, formation_rp_patients_ok: true, dosimetries_ok: true, competences_ok: false, visite_med_ok: true },
      })
    })

    it('le badge récapitulatif dans l\'en-tête affiche "Partielle"', async () => {
      await openHabilitationTab()
      expect(screen.getByText('Partielle')).toBeInTheDocument()
    })

    it('le badge "Partielle" a la classe warn (bg-warnBg)', async () => {
      await openHabilitationTab()
      expect(screen.getByText('Partielle').closest('span')).toHaveClass('bg-warnBg')
    })

    it("seuls les 3 items datés affichent \"À jour\" (pas l'en-tête)", async () => {
      await openHabilitationTab()
      expect(screen.getAllByText('À jour')).toHaveLength(3)
    })
  })

  // ── Scénario 9 bis : dates à jour mais une dosimétrie « Non inscrit » (décision E3) ──
  describe('Scénario 9 bis : dates à jour, dosimétrie opérationnelle non inscrite → en-tête "Partielle"', () => {
    beforeEach(() => {
      setupMocks({
        dosimetrie_passive_date: '2025-01-01',
        formation_rp_travailleurs_date: '2024-08-01',
        formation_rp_patients_date: '2020-08-01',
        visite_medicale_date_peremption: '2027-01-01',
      }, {
        statut: 'partielle',
        details: { formation_rp_ok: true, formation_rp_patients_ok: true, dosimetries_ok: false, competences_ok: true, visite_med_ok: true },
      })
    })

    it('ficheEnTete_uneDosimetrieNonInscrite_affichePartielleEnWarn', async () => {
      await openHabilitationTab()
      expect(screen.getByText('Partielle').closest('span')).toHaveClass('bg-warnBg')
    })

    it("ficheEnTete_uneDosimetrieNonInscrite_seulsLesItemsDatesAffichentAJour", async () => {
      await openHabilitationTab()
      expect(screen.getAllByText('À jour')).toHaveLength(3)
      expect(screen.getByText('Non inscrit')).toBeInTheDocument()
    })
  })

  // ── Scénario 9 ter : seule la dosimétrie passive est inscrite (backend « non_validee ») ──
  describe('Scénario 9 ter : seule la dosimétrie passive inscrite → en-tête "Non validée" comme la liste', () => {
    beforeEach(() => {
      setupMocks({ dosimetrie_passive_date: '2025-01-01' }, {
        statut: 'non_validee',
        details: { formation_rp_ok: false, formation_rp_patients_ok: false, dosimetries_ok: false, competences_ok: false, visite_med_ok: false },
      })
    })

    it('ficheEnTete_backendNonValidee_afficheNonValideeEnDanger', async () => {
      await openHabilitationTab()
      expect(screen.getByText('Non validée').closest('span')).toHaveClass('bg-dangerBg')
      expect(screen.queryByText('Partielle')).toBeNull()
    })
  })

  // ── Data-integrity cycle 2 : « Non validée » quel que soit l'item le plus urgent ──
  describe('Scénario 9 quater : dosimétrie passive inscrite et formation périmée, backend "non_validee"', () => {
    it('ficheEnTete_backendNonValideeAvecItemEnRetard_afficheNonValidee', async () => {
      setupMocks({ dosimetrie_passive_date: '2025-01-01', formation_rp_travailleurs_date: '2022-04-01' })

      await openHabilitationTab()

      expect(screen.getByText('Non validée').closest('span')).toHaveClass('bg-dangerBg')
      expect(screen.getAllByText('En retard')).toHaveLength(1)
    })

    it('ficheEnTete_backendPartielleAvecItemEnRetard_afficheEnRetard', async () => {
      setupMocks({ dosimetrie_passive_date: '2025-01-01', formation_rp_travailleurs_date: '2022-04-01' }, PARTIELLE)

      await openHabilitationTab()

      expect(screen.getAllByText('En retard')).toHaveLength(2)
      expect(screen.queryByText('Non validée')).toBeNull()
    })
  })

  // ── Scénario 8 : visite médicale via date + durée en mois ────────────────
  describe('Scénario 8 : visite médicale calculée par date + durée en mois', () => {
    describe('visite médicale en retard (date + 12 mois dépassée)', () => {
      beforeEach(() => {
        setupMocks({
          // visite_medicale_date + 12 mois = 2025-04-01 < 2026-05-27 → en_retard
          visite_medicale_date: '2024-04-01',
          visite_medicale_duree_mois: 12,
        })
      })

      it("la visite médicale affiche 'En retard', l'en-tête 'Non validée' (aucun critère rempli)", async () => {
        await openHabilitationTab()
        expect(screen.getAllByText('En retard')).toHaveLength(1)
        expect(screen.getByText('Non validée')).toBeInTheDocument()
      })
    })

    describe('visite médicale à prévoir (péremption dans 2 mois)', () => {
      beforeEach(() => {
        setupMocks({
          // péremption dans ~2 mois → dans la fenêtre d'alerte 3 mois → a_prevoir
          visite_medicale_date: '2025-07-15',
          visite_medicale_duree_mois: 12,
          // deadline = 2026-07-15 ≤ 2026-08-27 (today + 3 mois) → a_prevoir
        }, PARTIELLE)
      })

      it('la visite médicale affiche "À prévoir"', async () => {
        await openHabilitationTab()
        // 1 badge visite + 1 badge récapitulatif en-tête (worst = a_prevoir) = 2 "À prévoir"
        expect(screen.getAllByText('À prévoir')).toHaveLength(2)
      })
    })
  })

  // ── Scénario 10 (lot F, revue données cycle 1) : évaluation des compétences exigée ──
  describe('Scénario 10 : dates à jour, compétences des appareils validées, évaluation non tout-A → "Partielle"', () => {
    const datesAJour = {
      dosimetrie_passive_date: '2025-01-01',
      dosimetrie_operationnelle_date: '2025-01-01',
      formation_rp_travailleurs_date: '2024-08-01',
      formation_rp_patients_date: '2020-08-01',
      visite_medicale_date_peremption: '2027-01-01',
    }

    it('evaluationKo_badgeEnTetePartielle', async () => {
      setupMocks(datesAJour, {
        statut: 'partielle',
        details: {
          formation_rp_ok: true, formation_rp_patients_ok: true, dosimetries_ok: true, visite_med_ok: true,
          competences_ok: false, competences_appareils_ok: true, evaluation_ok: false,
        },
      })
      await openHabilitationTab()
      expect(screen.getByText('Partielle').closest('span')).toHaveClass('bg-warnBg')
      expect(screen.getAllByText('À jour')).toHaveLength(3)
    })

    it('evaluationOk_badgeEnTeteAJour', async () => {
      setupMocks(datesAJour, {
        statut: 'validee',
        details: {
          formation_rp_ok: true, formation_rp_patients_ok: true, dosimetries_ok: true, visite_med_ok: true,
          competences_ok: true, competences_appareils_ok: true, evaluation_ok: true,
        },
      })
      await openHabilitationTab()
      expect(screen.queryByText('Partielle')).toBeNull()
      expect(screen.getAllByText('À jour')).toHaveLength(4)
    })
  })
})
