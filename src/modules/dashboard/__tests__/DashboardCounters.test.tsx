/**
 * Tests E2E — Dashboard : compteurs KPI "En retard" et "À prévoir"
 *
 * Date de référence : 2026-05-27 (vi.setSystemTime) → résultats déterministes.
 *
 * Règles métier testées :
 *  - Les items habilitation en retard (dosimétrie, formation, visite) font
 *    monter le compteur "En retard" du Dashboard.
 *  - Les items à prévoir font monter le compteur "À prévoir".
 *  - Chaque travailleur contribue indépendamment aux compteurs.
 *  - Les dates null (non renseignées) ne contribuent à aucun compteur.
 *
 * Seuil dans Dashboard (alertCategories) : alertMonths = 3 pour toutes les rubriques,
 * identique à la page Actions (danger + warn + non renseigné).
 */

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { renderWithProviders, screen, waitFor, within } from '../../../test/test-utils'
import { invoke } from '@tauri-apps/api/core'
import Dashboard from '../Dashboard'
import type { AFormer, EvaluationResume, HabilitationDetails, Travailleur, Habilitation, HabilitationStatus } from '../../../types/domain'

const FIXED_DATE = new Date('2026-05-27T00:00:00')

// ── Helpers ──────────────────────────────────────────────────────────────────

const makeTravailleur = (id: number, nom: string): Travailleur => ({
  id,
  etablissement_id: 1,
  nom,
  prenom: 'Test',
  sexe: null,
  date_naissance: null,
  lieu_naissance: null,
  pays_naissance: null,
  fonction: null,
  date_debut_activite: null,
  categorie_reglementaire: null,
  numero_adeli_rpps: null,
  email: null,
  telephone: null,
  numero_securite_sociale: null,
  numero_porteur_dosimetrie_passive: null,
  numero_suivi_medical: null,
  numero_dosimetrie_operationnelle: null,
  created_at: '2025-01-01T00:00:00Z',
  updated_at: '2025-01-01T00:00:00Z',
})

const baseHab = (travailleurId: number, overrides: Partial<Habilitation> = {}): Habilitation => ({
  id: travailleurId,
  travailleur_id: travailleurId,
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
  ...overrides,
})

const habStatus = (statut: HabilitationStatus['statut'], details: Partial<HabilitationDetails> = {}): HabilitationStatus => ({
  statut,
  details: {
    formation_rp_ok: statut === 'validee',
    formation_rp_patients_ok: statut === 'validee',
    dosimetries_ok: statut === 'validee',
    competences_ok: statut === 'validee',
    visite_med_ok: statut === 'validee',
    ...details,
  },
})

function setupMocks(
  travailleurs: Travailleur[],
  habilitations: Record<number, Partial<Habilitation>>,
  habStatuses: Record<number, HabilitationStatus['statut']> = {},
  aFormer: AFormer[] = [],
  evaluation: { details?: Partial<HabilitationDetails>; dernieres?: EvaluationResume[] } = {},
) {
  vi.mocked(invoke).mockImplementation(async (cmd, args?: unknown) => {
    const a = args as { travailleurId?: number } | undefined
    switch (cmd) {
      case 'travailleur_list':
        return travailleurs
      case 'habilitation_compute': {
        const tId = a?.travailleurId ?? 0
        return habStatus(habStatuses[tId] ?? 'non_validee', evaluation.details)
      }
      case 'habilitation_get_for_travailleur': {
        const tId = a?.travailleurId ?? 0
        return baseHab(tId, habilitations[tId] ?? {})
      }
      case 'appareil_list':
        return [{ id: 10, designation: 'Arceau' }]
      case 'verification_list':
        return []
      case 'controle_qualite_list':
        return []
      case 'formation_a_former':
        return aFormer
      case 'evaluation_dernieres':
        return evaluation.dernieres ?? []
      default:
        return []
    }
  })
}

// ── Tests ─────────────────────────────────────────────────────────────────────

describe('Dashboard — compteurs KPI basés sur les habilitations', () => {

  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    vi.setSystemTime(FIXED_DATE)
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  describe('Dosimétries inscrites il y a plus de 2 ans → sans échéance (lot E), aucun retard', () => {
    beforeEach(() => {
      setupMocks(
        [makeTravailleur(1, 'Dupont')],
        {
          1: {
            // Ancien calcul : 2024-04-01 + 2 ans = 2026-04-01 < 2026-05-27 → « en retard ».
            dosimetrie_passive_date: '2024-04-01',
            dosimetrie_operationnelle_date: '2024-04-01',
            delai_alerte_dosimetrie_passive: 6,
          },
        }
      )
    })

    it("la source Dosimétrie n'affiche ni retard ni à prévoir", async () => {
      renderWithProviders(<Dashboard />, { route: '/' })
      await waitFor(() => {
        expect(screen.getAllByText('Dosimétrie').length).toBeGreaterThan(0)
        expect(screen.getAllByText(/non renseigné/).length).toBeGreaterThan(0)
      })
      expect(screen.queryByText(/\d+ retard/)).toBeNull()
      expect(screen.queryByText(/\d+ à prévoir/)).toBeNull()
    })
  })

  describe('Formation RP travailleurs en retard → "1 retard" dans Formations', () => {
    beforeEach(() => {
      setupMocks(
        [makeTravailleur(1, 'Dupont')],
        {
          1: {
            // deadline 2025-01-01 < 2026-05-27 → en_retard (alertMonths=3)
            formation_rp_travailleurs_date: '2022-01-01',
          },
        }
      )
    })

    it('la source Formations affiche "1 retard"', async () => {
      renderWithProviders(<Dashboard />, { route: '/' })
      await waitFor(() => {
        expect(screen.getByText('Formations')).toBeInTheDocument()
      })
      await waitFor(() => {
        expect(screen.getByText('1 retard')).toBeInTheDocument()
      })
    })
  })

  describe('Visite médicale en retard → "1 retard" dans Visites médicales', () => {
    beforeEach(() => {
      setupMocks(
        [makeTravailleur(1, 'Dupont')],
        {
          1: {
            // péremption 2026-04-01 < 2026-05-27 → en_retard (alertMonths=3)
            visite_medicale_date_peremption: '2026-04-01',
          },
        }
      )
    })

    it('la source Visites médicales affiche "1 retard"', async () => {
      renderWithProviders(<Dashboard />, { route: '/' })
      await waitFor(() => {
        expect(screen.getByText('Visites médicales')).toBeInTheDocument()
      })
      await waitFor(() => {
        expect(screen.getByText('1 retard')).toBeInTheDocument()
      })
    })
  })

  describe('Formation RP travailleurs à prévoir → "1 à prévoir" dans Formations', () => {
    beforeEach(() => {
      setupMocks(
        [makeTravailleur(1, 'Dupont')],
        {
          1: {
            // deadline 2026-06-01 ≤ 2026-06-27 (today + 1 mois, délai par défaut formation) → a_prevoir
            formation_rp_travailleurs_date: '2023-06-01',
          },
        }
      )
    })

    it('la source Formations affiche "1 à prévoir"', async () => {
      renderWithProviders(<Dashboard />, { route: '/' })
      await waitFor(() => {
        expect(screen.getByText('Formations')).toBeInTheDocument()
      })
      await waitFor(() => {
        expect(screen.getByText('1 à prévoir')).toBeInTheDocument()
      })
    })
  })

  describe('Visite médicale à prévoir → "1 à prévoir" dans Visites médicales', () => {
    beforeEach(() => {
      setupMocks(
        [makeTravailleur(1, 'Dupont')],
        {
          1: {
            // péremption 2026-07-01 ≤ 2026-08-27 → a_prevoir (alertMonths=3)
            visite_medicale_date_peremption: '2026-07-01',
          },
        }
      )
    })

    it('la source Visites médicales affiche "1 à prévoir"', async () => {
      renderWithProviders(<Dashboard />, { route: '/' })
      await waitFor(() => {
        expect(screen.getByText('Visites médicales')).toBeInTheDocument()
      })
      await waitFor(() => {
        expect(screen.getByText('1 à prévoir')).toBeInTheDocument()
      })
    })
  })

  describe('Évaluation (lot F) et formation aux appareils (lot G) → non renseigné dans « Formation appareils et évaluations »', () => {
    const ligneCompetences = () => screen.getByText('Formation appareils et évaluations', { selector: 'div' }).parentElement as HTMLElement

    it('competencesCounters_evaluationManquante_compteNonRenseigne', async () => {
      setupMocks([makeTravailleur(1, 'Dupont')], {}, {}, [],
        { details: { evaluation_ok: false, formations_ok: true } })
      renderWithProviders(<Dashboard />, { route: '/' })
      await waitFor(() => expect(within(ligneCompetences()).getByText('1 non renseigné')).toBeInTheDocument())
    })

    it('competencesCounters_appareilAFormer_compteNonRenseigneJamaisEnRetard', async () => {
      setupMocks([makeTravailleur(1, 'Dupont')], {}, {}, [{ travailleur_id: 1, appareil_id: 10 }],
        { details: { evaluation_ok: true, formations_ok: false } })
      renderWithProviders(<Dashboard />, { route: '/' })
      await waitFor(() => expect(within(ligneCompetences()).getByText('1 non renseigné')).toBeInTheDocument())
      expect(within(ligneCompetences()).queryByText(/retard|à prévoir/)).not.toBeInTheDocument()
    })

    it('competencesCounters_evaluationEtAFormer_compteDeux', async () => {
      setupMocks([makeTravailleur(1, 'Dupont')], {}, {}, [{ travailleur_id: 1, appareil_id: 10 }],
        { details: { evaluation_ok: false, formations_ok: false },
          dernieres: [{ travailleur_id: 1, evaluation_id: 1, date_evaluation: '2026-05-01', non_acquis: ['Item'] }] })
      renderWithProviders(<Dashboard />, { route: '/' })
      await waitFor(() => expect(within(ligneCompetences()).getByText('2 non renseignés')).toBeInTheDocument())
    })

    it('competencesCounters_aFormerAutreTravailleur_nonCompte', async () => {
      setupMocks([makeTravailleur(1, 'Dupont')], {}, {}, [{ travailleur_id: 99, appareil_id: 10 }],
        { details: { evaluation_ok: true, formations_ok: true } })
      renderWithProviders(<Dashboard />, { route: '/' })
      await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith('formation_a_former', { etablissementId: 1 }))
      await screen.findAllByText('Formation appareils et évaluations')
      expect(within(ligneCompetences()).queryByText(/non renseigné/)).not.toBeInTheDocument()
    })

    it('competencesCounters_evaluationOk_rienACompter', async () => {
      setupMocks([makeTravailleur(1, 'Dupont')], {}, {}, [],
        { details: { evaluation_ok: true, formations_ok: true } })
      renderWithProviders(<Dashboard />, { route: '/' })
      await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith('habilitation_compute', { travailleurId: 1 }))
      await screen.findAllByText('Formation appareils et évaluations')
      expect(within(ligneCompetences()).queryByText(/non renseigné/)).not.toBeInTheDocument()
    })
  })

  describe('Dates null ne contribuent pas aux compteurs', () => {
    beforeEach(() => {
      setupMocks(
        [makeTravailleur(1, 'Dupont')],
        { 1: {} } // toutes dates null
      )
    })

    it('aucun danger ni warn (les dates vides sont « non renseignées », pas « à jour »)', async () => {
      renderWithProviders(<Dashboard />, { route: '/' })
      await waitFor(() => {
        expect(screen.getAllByText('Dosimétrie').length).toBeGreaterThan(0)
      })
      await waitFor(() => {
        // Aucun badge "N retard" ou "N à prévoir" ne doit être présent
        expect(screen.queryByText(/\d+ retard/)).toBeNull()
        expect(screen.queryByText(/\d+ à prévoir/)).toBeNull()
      })
    })
  })

  describe('Plusieurs travailleurs contribuent indépendamment', () => {
    beforeEach(() => {
      setupMocks(
        [makeTravailleur(1, 'Dupont'), makeTravailleur(2, 'Martin')],
        {
          1: {
            // Dupont : inscrit en dosimétrie passive seulement
            dosimetrie_passive_date: '2024-04-01',
          },
          2: {
            // Martin : inscrit en dosimétrie opérationnelle seulement
            dosimetrie_operationnelle_date: '2024-04-01',
          },
        }
      )
    })

    it('la source Dosimétrie compte 2 non inscrits (1 par travailleur), jamais en retard', async () => {
      renderWithProviders(<Dashboard />, { route: '/' })
      await waitFor(() => {
        expect(screen.getAllByText('Dosimétrie').length).toBeGreaterThan(0)
      })
      await waitFor(() => {
        const ligne = screen.getByText('Dosimétrie', { selector: 'div' }).parentElement as HTMLElement
        expect(within(ligne).getByText('2 non renseignés')).toBeInTheDocument()
      })
      expect(screen.queryByText(/\d+ retard/)).toBeNull()
    })
  })

  describe('Mix en retard + à prévoir pour le même travailleur', () => {
    beforeEach(() => {
      setupMocks(
        [makeTravailleur(1, 'Dupont')],
        {
          1: {
            // dosimétrie passive inscrite il y a plus de 2 ans : sans échéance (lot E)
            dosimetrie_passive_date: '2024-04-01',
            // formation RP travailleurs à prévoir
            formation_rp_travailleurs_date: '2023-06-01',
            // visite médicale en retard
            visite_medicale_date_peremption: '2026-04-01',
          },
        }
      )
    })

    it('Visites affiche "1 retard", Formations "1 à prévoir", Dosimétrie aucun retard', async () => {
      renderWithProviders(<Dashboard />, { route: '/' })
      await waitFor(() => {
        expect(screen.getAllByText('Dosimétrie').length).toBeGreaterThan(0)
      })
      await waitFor(() => {
        // Seule la visite médicale est en retard (la dosimétrie n'a plus d'échéance)
        expect(screen.getAllByText('1 retard')).toHaveLength(1)
      })
      await waitFor(() => {
        expect(screen.getByText('1 à prévoir')).toBeInTheDocument()
      })
    })
  })
})
