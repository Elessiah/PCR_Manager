/**
 * Dashboard — cohérence des statuts avec la page Actions et la fiche appareil.
 *
 * Date de référence : 2026-11-30 (vi.setSystemTime) → aujourd'hui + 3 mois = 2027-02-28.
 *
 *  1. Échéances prioritaires : mêmes seuils (3 mois pour les appareils, délai par item pour les
 *     habilitations) et mêmes libellés que la page Actions.
 *  2. Sources des alertes : une donnée jamais saisie n'est pas « À jour ».
 *  3. KPI « À jour » : « Conforme » seulement si tous les travailleurs sont validés.
 *  4. Parc d'appareils : pire statut (vérifs + CQ internes), « Incomplet » si jamais saisi.
 */

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { renderWithProviders, screen, within } from '../../../test/test-utils'
import userEvent from '@testing-library/user-event'
import { invoke } from '@tauri-apps/api/core'
import Dashboard from '../Dashboard'
import type { Appareil, ControleQualite, Habilitation, HabilitationStatus, Travailleur, VerificationTechnique } from '../../../types/domain'

const FIXED_DATE = new Date('2026-11-30T10:00:00')

const travailleur = (id: number): Travailleur => ({
  id,
  etablissement_id: 1,
  nom: `Nom${id}`,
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

const emptyHab = (travailleurId: number, overrides: Partial<Habilitation> = {}): Habilitation => ({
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

const habStatus = (statut: HabilitationStatus['statut']): HabilitationStatus => {
  const ok = statut === 'validee'
  return {
    statut,
    details: { formation_rp_ok: ok, formation_rp_patients_ok: ok, dosimetries_ok: ok, competences_ok: ok, visite_med_ok: ok, evaluation_ok: ok, formations_ok: ok },
  }
}

const appareil = (id: number, designation: string) =>
  ({
    id,
    etablissement_id: 1,
    designation,
    marque: null,
    modele: null,
    numero_serie: null,
    type_: 'radiologie',
    annee_mise_en_service: null,
    lieu_utilisation: null,
    utilisation_partagee: 0,
    tension_nominale_kv: null,
    intensite_maximale_ma: null,
    created_at: '2025-01-01',
    updated_at: '2025-01-01',
  }) as unknown as Appareil

const verif = (id: number, appareilId: number, type_: string, date_realisation: string): VerificationTechnique => ({
  id,
  appareil_id: appareilId,
  type_,
  date_realisation,
  realise_par: null,
  organisme: null,
  observations: null,
  created_at: date_realisation,
})

const cq = (
  id: number, appareilId: number, type_: string, date_echeance: string, statut = 'planifie', externeId: number | null = null,
): ControleQualite => ({
  id,
  appareil_id: appareilId,
  type_,
  date_realisation: null,
  date_echeance,
  // Un interne appartient au cycle de son CQ externe ; sans lien il est « détaché » et ignoré.
  controle_externe_id: externeId,
  organisme: null,
  realise_par: null,
  statut,
  observations: null,
  created_at: '2025-01-01',
})

interface Scenario {
  travailleurs?: Travailleur[]
  habilitations?: Record<number, Partial<Habilitation>>
  statuts?: Record<number, HabilitationStatus['statut']>
  appareils?: Appareil[]
  verifications?: VerificationTechnique[]
  controles?: ControleQualite[]
}

function setup(s: Scenario) {
  vi.mocked(invoke).mockImplementation(async (cmd, args?: unknown) => {
    const tId = (args as { travailleurId?: number } | undefined)?.travailleurId ?? 0
    switch (cmd) {
      case 'travailleur_list': return s.travailleurs ?? []
      case 'habilitation_compute': return habStatus(s.statuts?.[tId] ?? 'non_validee')
      case 'habilitation_get_for_travailleur': return emptyHab(tId, s.habilitations?.[tId] ?? {})
      case 'appareil_list': return s.appareils ?? []
      case 'verification_list': return s.verifications ?? []
      case 'controle_qualite_list': return s.controles ?? []
      default: return []
    }
  })
}

/** Le scénario constaté dans le navigateur. */
const scenarioNavigateur: Scenario = {
  travailleurs: [travailleur(1)],
  appareils: [appareil(1, 'Arceau bloc')],
  // Vérification annuelle réalisée le 10/01/2025 → échéance 10/01/2026 (échue) ; pas de triennale.
  verifications: [verif(1, 1, 'annuelle_interne', '2025-01-10')],
  controles: [
    // Cycle courant : CQ externe du 15/10/2026 et ses internes, en chaîne (lot H) : 1ᵉʳ interne
    // le 15/01/2027 (dans 46 jours → à prévoir, rappel CQ par défaut 2 mois), 2ᵉ le 15/04/2027
    // (hors seuil). Les échéances stockées sont ignorées.
    { ...cq(10, 1, 'externe', '2026-10-15', 'realise'), date_realisation: '2026-10-15' },
    cq(1, 1, 'partiel_interne', '2027-02-27', 'planifie', 10),
    cq(2, 1, 'partiel_interne', '2027-03-10', 'planifie', 10),
  ],
}

/** Ligne « Sources des alertes » d'un libellé donné. */
function sourceRow(label: string): HTMLElement {
  return screen.getByText(label, { selector: 'div' }).parentElement as HTMLElement
}

/** Compteur d'une ligne de légende du parc d'appareils. */
function parcCount(label: string): string {
  const legend = screen.getByText('Incomplet / non renseigné').parentElement!.parentElement as HTMLElement
  const row = within(legend).getByText(label).parentElement as HTMLElement
  return row.lastElementChild!.textContent ?? ''
}

describe('Dashboard — cohérence avec la page Actions et la fiche appareil', () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true })
    vi.setSystemTime(FIXED_DATE)
  })

  afterEach(() => {
    vi.useRealTimers()
  })

  describe('1. Échéances prioritaires : même seuil que la page Actions', () => {
    it('une échéance CQ dans le délai de rappel est « À prévoir » (pas « À jour »), la suivante est exclue', async () => {
      setup(scenarioNavigateur)
      renderWithProviders(<Dashboard />, { route: '/' })

      const row = (await screen.findByText('15/01/2027')).closest('tr') as HTMLElement
      expect(within(row).getByText('À prévoir')).toBeInTheDocument()
      expect(within(row).queryByText('À jour')).toBeNull()
      expect(within(row).getByText('dans 2 mois')).toBeInTheDocument()
      expect(screen.queryByText('15/04/2027')).toBeNull()
      expect(screen.queryByText('27/02/2027')).toBeNull()

      const rowVerif = screen.getByText('10/01/2026').closest('tr') as HTMLElement
      expect(within(rowVerif).getByText('En retard')).toBeInTheDocument()
      // Même format que la page Actions (324 jours → « il y a 11 mois »).
      expect(within(rowVerif).getByText('il y a 11 mois')).toBeInTheDocument()
    })

    it('le type affiché correspond à la rubrique (Formation…)', async () => {
      setup({
        travailleurs: [travailleur(1)],
        habilitations: { 1: { formation_rp_patients_date: '2019-12-15' } }, // échéance 15/12/2026 → à prévoir
      })
      renderWithProviders(<Dashboard />, { route: '/' })

      const row = (await screen.findByText('15/12/2026')).closest('tr') as HTMLElement
      expect(within(row).getByText('Formation')).toBeInTheDocument()
      expect(within(row).getByText('À prévoir')).toBeInTheDocument()
      expect(within(row).getByText('dans 15 j')).toBeInTheDocument()
    })

    it('le KPI « À prévoir » compte les mêmes échéances que la liste', async () => {
      setup(scenarioNavigateur)
      renderWithProviders(<Dashboard />, { route: '/' })
      await screen.findByText('15/01/2027')
      expect(screen.getAllByText('1 action').length).toBeGreaterThanOrEqual(2) // 1 en retard + 1 à prévoir
    })
  })

  describe('2. Sources des alertes : jamais « À jour » pour une donnée non saisie', () => {
    it('travailleur sans aucune donnée → badges « non renseigné »', async () => {
      setup(scenarioNavigateur)
      renderWithProviders(<Dashboard />, { route: '/' })
      await screen.findByText('Sources des alertes')

      expect(within(sourceRow('Formations')).getByText('2 non renseignés')).toBeInTheDocument()
      expect(within(sourceRow('Visites médicales')).getByText('1 non renseigné')).toBeInTheDocument()
      expect(within(sourceRow('Dosimétrie')).getByText('2 non renseignés')).toBeInTheDocument()
      expect(within(sourceRow('Formation appareils et évaluations')).getByText('1 non renseigné')).toBeInTheDocument()
      expect(within(sourceRow('Vérifications')).getByText('1 retard')).toBeInTheDocument()
      expect(within(sourceRow('Contrôles qualité')).getByText('1 à prévoir')).toBeInTheDocument()
      for (const label of ['Formations', 'Visites médicales', 'Dosimétrie', 'Formation appareils et évaluations', 'Vérifications', 'Contrôles qualité']) {
        expect(within(sourceRow(label)).queryByText('À jour')).toBeNull()
      }
    })

    it('appareil sans contrôle qualité ni mise en service → « Contrôles qualité » : 1 non renseigné (comme Actions)', async () => {
      setup({ travailleurs: [travailleur(1)], appareils: [appareil(1, 'Arceau bloc')] })
      renderWithProviders(<Dashboard />, { route: '/' })
      await screen.findByText('Sources des alertes')

      expect(within(sourceRow('Contrôles qualité')).getByText('1 non renseigné')).toBeInTheDocument()
    })

    it('« À jour » seulement quand tout est renseigné et valide', async () => {
      setup({
        travailleurs: [travailleur(1)],
        statuts: { 1: 'validee' },
        habilitations: {
          1: {
            dosimetrie_passive_date: '2026-06-01',
            dosimetrie_operationnelle_date: '2026-06-01',
            formation_rp_travailleurs_date: '2026-06-01',
            formation_rp_patients_date: '2026-06-01',
            visite_medicale_date: '2026-09-01',
          },
        },
      })
      renderWithProviders(<Dashboard />, { route: '/' })
      await screen.findByText('Sources des alertes')

      for (const label of ['Formations', 'Visites médicales', 'Dosimétrie', 'Formation appareils et évaluations']) {
        expect(within(sourceRow(label)).getByText('À jour')).toBeInTheDocument()
      }
      // Aucun appareil → pas « À jour » mais « Aucune donnée ».
      expect(within(sourceRow('Vérifications')).getByText('Aucune donnée')).toBeInTheDocument()
      expect(within(sourceRow('Contrôles qualité')).getByText('Aucune donnée')).toBeInTheDocument()
    })

    it('aucun travailleur ni appareil → « Aucune donnée » partout', async () => {
      setup({})
      renderWithProviders(<Dashboard />, { route: '/' })
      await screen.findByText('Sources des alertes')
      for (const label of ['Formations', 'Visites médicales', 'Dosimétrie', 'Formation appareils et évaluations', 'Vérifications', 'Contrôles qualité']) {
        expect(within(sourceRow(label)).getByText('Aucune donnée')).toBeInTheDocument()
      }
    })
  })

  describe('3. KPI « À jour »', () => {
    it('0 / 1 travailleur validé → « 1 à régulariser », pas « Conforme »', async () => {
      setup(scenarioNavigateur)
      renderWithProviders(<Dashboard />, { route: '/' })
      expect(await screen.findByText('0 / 1')).toBeInTheDocument()
      expect(screen.getByText('1 à régulariser')).toBeInTheDocument()
      expect(screen.queryByText('Conforme')).toBeNull()
    })

    it('habilitation partielle → toujours à régulariser', async () => {
      setup({ travailleurs: [travailleur(1), travailleur(2)], statuts: { 1: 'validee', 2: 'partielle' } })
      renderWithProviders(<Dashboard />, { route: '/' })
      expect(await screen.findByText('1 / 2')).toBeInTheDocument()
      expect(screen.getByText('1 à régulariser')).toBeInTheDocument()
      expect(screen.queryByText('Conforme')).toBeNull()
    })

    it('tous les travailleurs validés → « Conforme »', async () => {
      setup({ travailleurs: [travailleur(1), travailleur(2)], statuts: { 1: 'validee', 2: 'validee' } })
      renderWithProviders(<Dashboard />, { route: '/' })
      expect(await screen.findByText('2 / 2')).toBeInTheDocument()
      expect(screen.getByText('Conforme')).toBeInTheDocument()
    })
  })

  describe("4. Parc d'appareils : même statut global que la fiche appareil", () => {
    it('vérification annuelle échue → « En retard » (même si un CQ est seulement à prévoir)', async () => {
      setup(scenarioNavigateur)
      renderWithProviders(<Dashboard />, { route: '/' })
      await screen.findByText('Incomplet / non renseigné')
      expect(parcCount('En retard')).toBe('1')
      expect(parcCount('À prévoir')).toBe('0')
      expect(parcCount('Valide')).toBe('0')
    })

    it('vérification jamais saisie → « Incomplet / non renseigné », pas « Valide »', async () => {
      setup({
        appareils: [appareil(1, 'Arceau bloc')],
        verifications: [verif(1, 1, 'annuelle_interne', '2026-10-01')], // à jour, pas de triennale
        controles: [cq(1, 1, 'externe', '2027-10-01', 'realise')],
      })
      renderWithProviders(<Dashboard />, { route: '/' })
      await screen.findByText('Incomplet / non renseigné')
      expect(parcCount('Incomplet / non renseigné')).toBe('1')
      expect(parcCount('Valide')).toBe('0')
    })

    it('tout renseigné, mais un CQ interne jamais réalisé → « À venir », pas « Valide »', async () => {
      setup({
        appareils: [appareil(1, 'Arceau bloc')],
        verifications: [verif(1, 1, 'annuelle_interne', '2026-10-01'), verif(2, 1, 'triennale_externe', '2025-06-01')],
        controles: [cq(1, 1, 'externe', '2027-10-01', 'realise'), cq(2, 1, 'partiel_interne', '2027-06-01', 'planifie', 1)],
      })
      renderWithProviders(<Dashboard />, { route: '/' })
      await screen.findByText('Incomplet / non renseigné')
      expect(parcCount('À venir')).toBe('1')
      expect(parcCount('Valide')).toBe('0')
      expect(parcCount('Incomplet / non renseigné')).toBe('0')
    })

    it('chaque élément réalisé au moins une fois et rien de dû → « Valide »', async () => {
      setup({
        appareils: [appareil(1, 'Arceau bloc')],
        verifications: [verif(1, 1, 'annuelle_interne', '2026-10-01'), verif(2, 1, 'triennale_externe', '2025-06-01')],
        controles: [
          cq(1, 1, 'externe', '2026-10-01', 'realise'),
          cq(2, 1, 'partiel_interne', '2026-10-20', 'realise', 1),
          cq(3, 1, 'complet_interne', '2026-11-10', 'realise', 1),
          cq(4, 1, 'partiel_interne', '2027-06-01', 'planifie', 1),
        ],
      })
      renderWithProviders(<Dashboard />, { route: '/' })
      await screen.findByText('Incomplet / non renseigné')
      expect(parcCount('Valide')).toBe('1')
      expect(parcCount('À venir')).toBe('0')
    })

    it('totaux : chaque appareil compté une fois ; « À venir » ne prend qu’aux « Valide »', async () => {
      setup({
        appareils: [appareil(1, 'Retard'), appareil(2, 'Jamais saisi'), appareil(3, 'À venir'), appareil(4, 'Valide')],
        verifications: [
          verif(1, 1, 'annuelle_interne', '2025-01-01'),
          verif(3, 3, 'annuelle_interne', '2026-10-01'), verif(4, 3, 'triennale_externe', '2025-06-01'),
          verif(5, 4, 'annuelle_interne', '2026-10-01'), verif(6, 4, 'triennale_externe', '2025-06-01'),
        ],
        controles: [
          cq(1, 1, 'externe', '2026-10-01', 'realise'),
          cq(3, 3, 'externe', '2027-10-01', 'realise'), cq(4, 3, 'partiel_interne', '2027-06-01', 'planifie', 3),
          cq(5, 4, 'externe', '2026-10-01', 'realise'), cq(6, 4, 'partiel_interne', '2026-10-20', 'realise', 5),
          cq(7, 4, 'complet_interne', '2026-11-10', 'realise', 5), cq(8, 4, 'partiel_interne', '2027-06-01', 'planifie', 5),
        ],
      })
      renderWithProviders(<Dashboard />, { route: '/' })
      await screen.findByText('Incomplet / non renseigné')
      const n = (testId: string) => Number(screen.getByTestId(testId).textContent)
      expect(n('parc-en-retard')).toBe(1)
      expect(n('parc-incomplet')).toBe(1)
      expect(n('parc-a-venir')).toBe(1)
      expect(n('parc-valide')).toBe(1)
      expect(n('parc-a-prevoir')).toBe(0)
      expect(n('parc-valide') + n('parc-a-venir') + n('parc-a-prevoir') + n('parc-en-retard') + n('parc-incomplet')).toBe(4)
    })
  })

  describe("5. Modale d'import", () => {
    it("explique que l'import ajoute sans remplacer les éléments existants", async () => {
      setup({})
      renderWithProviders(<Dashboard />, { route: '/' })
      const user = userEvent.setup({ advanceTimers: vi.advanceTimersByTime })
      await user.click(await screen.findByText('Données'))
      await user.click(screen.getByText('Importer (chiffré)'))
      const help = await screen.findByTestId('import-help')
      expect(help).toHaveTextContent(/s'ajoutent à celles déjà présentes/)
      expect(help).toHaveTextContent(/ni remplacé ni mis à jour/)
    })
  })
})

