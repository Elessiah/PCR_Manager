import { describe, it, expect, vi } from 'vitest'
import { renderWithProviders, screen, waitFor, fireEvent } from '../../../test/test-utils'
import userEvent from '@testing-library/user-event'
import { invoke } from '@tauri-apps/api/core'
import TravailleurFiche from '../TravailleurFiche'
import type {
  Travailleur,
  HabilitationStatus,
  FormationAppareil,
  Appareil,
} from '../../../types/domain'

vi.mocked(invoke)

const mockTravailleur: Travailleur = {
  id: 1,
  etablissement_id: 1,
  nom: 'Dupont',
  prenom: 'Jean',
  sexe: 'M',
  date_naissance: '1980-01-15',
  lieu_naissance: 'Paris',
  pays_naissance: 'France',
  fonction: 'Radiologiste',
  date_debut_activite: '2010-06-01',
  categorie_reglementaire: 'A',
  numero_adeli_rpps: '12345678',
  email: 'jean.dupont@example.com',
  telephone: '06 12 34 56 78',
  numero_securite_sociale: '1800112345678901',
  numero_porteur_dosimetrie_passive: 'DP001',
  numero_suivi_medical: 'SM001',
  numero_dosimetrie_operationnelle: null,
  created_at: '2025-01-01T00:00:00Z',
  updated_at: '2025-01-01T00:00:00Z',
}

const mockHabilitationStatus: HabilitationStatus = {
  statut: 'validee',
  details: {
    formation_rp_ok: true,
    formation_rp_patients_ok: true,
    dosimetries_ok: true,
    competences_ok: false,
    visite_med_ok: true,
  },
}

const mockFormations: FormationAppareil[] = [
  { travailleur_id: 1, appareil_id: 1, date_formation: '2024-01-15' },
]

const mockAppareils: Appareil[] = [
  {
    id: 1,
    etablissement_id: 1,
    designation: 'Scanner CT General Electric',
    marque: 'General Electric',
    modele: 'LightSpeed',
    numero_serie: 'GE12345',
    type_: 'Scanner',
    annee_mise_en_service: 2015,
    lieu_utilisation: 'Département Radiologie',
    utilisation_partagee: 0,
    tension_nominale_kv: 120,
    intensite_maximale_ma: 300,
    created_at: '2025-01-01T00:00:00Z',
    updated_at: '2025-01-01T00:00:00Z',
  },
]

vi.mocked(invoke).mockImplementation(async (cmd: string) => {
  switch (cmd) {
    case 'travailleur_get':
      return mockTravailleur
    case 'travailleur_list':
      return [mockTravailleur]
    case 'habilitation_compute':
      return mockHabilitationStatus
    case 'habilitation_get_for_travailleur':
      return {
        id: 1,
        travailleur_id: 1,
        dosimetrie_passive_date: null,
        dosimetrie_operationnelle_date: null,
        formation_rp_travailleurs_date: null,
        formation_rp_patients_date: null,
        visite_medicale_date: null,
        visite_medicale_duree_mois: 12,
        visite_medicale_date_peremption: null,
        updated_at: '2025-01-01T00:00:00Z',
        delai_alerte_dosimetrie_passive: null,
        delai_alerte_dosimetrie_op: null,
        delai_alerte_formation_rp_trav: null,
        delai_alerte_formation_rp_pat: null,
        delai_alerte_visite_med: null,
      }
    case 'formation_list_for_travailleur':
      return mockFormations
    case 'appareil_list':
      return mockAppareils
    case 'travailleur_appareil_list':
      return [1]
    case 'habilitation_config_get':
      return []
    default:
      return null
  }
})

describe('TravailleurFiche', () => {

  it('should display travailleur details', async () => {
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })

    await screen.findByRole('heading', { name: /Jean\s+Dupont/ })
    expect(screen.getAllByText('Radiologiste').length).toBeGreaterThanOrEqual(1)
  })

  it('should have two tabs: Données personnelles and Habilitation', async () => {
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })

    await screen.findByText('Données personnelles')
    expect(screen.getByRole('button', { name: /Habilitation/ })).toBeInTheDocument()
  })

  it('should display Données personnelles tab by default', async () => {
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })

    await screen.findByText('Identité')
    expect(screen.getByText('Activité professionnelle')).toBeInTheDocument()
  })

  it('should switch to Habilitation tab and display items', async () => {
    const user = userEvent.setup()
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })

    const habilitationTab = await screen.findByRole('button', { name: /Habilitation/ })
    await user.click(habilitationTab)

    await screen.findByText('Items d\'habilitation')
  })

  it('should display 5 habilitation items', async () => {
    const user = userEvent.setup()
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })

    const habilitationTab = await screen.findByRole('button', { name: /Habilitation/ })
    await user.click(habilitationTab)

    await screen.findByText('Formation RP travailleurs')
    expect(screen.getByText('Dosimétrie passive')).toBeInTheDocument()
    expect(screen.getByText('Dosimétrie opérationnelle')).toBeInTheDocument()
    expect(screen.getByText('Formation RP patients')).toBeInTheDocument()
    expect(screen.getByText('Visite médicale')).toBeInTheDocument()
  })

  it('should display formation à l\'utilisation des appareils section', async () => {
    const user = userEvent.setup()
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })

    const habilitationTab = await screen.findByRole('button', { name: /Habilitation/ })
    await user.click(habilitationTab)

    await screen.findByText('Appareils et formation')
  })

  it('should call travailleur_get with correct id', async () => {
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })

    await screen.findByRole('heading', { name: /Jean\s+Dupont/ })
    expect(vi.mocked(invoke)).toHaveBeenCalledWith('travailleur_get', { id: 1 })
  })

  it('should call habilitation_compute when accessing Habilitation tab', async () => {
    const user = userEvent.setup()
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })

    const habilitationTab = await screen.findByRole('button', { name: /Habilitation/ })
    await user.click(habilitationTab)

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('habilitation_compute', {
        travailleurId: 1,
      })
    })
  })

  it('should call formation_list_for_travailleur and show the training date', async () => {
    const user = userEvent.setup()
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })

    const habilitationTab = await screen.findByRole('button', { name: /Habilitation/ })
    await user.click(habilitationTab)

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith(
        'formation_list_for_travailleur',
        { travailleurId: 1 }
      )
    })
    expect(await screen.findByText('Formé le 15/01/2024')).toBeInTheDocument()
  })

  describe('Modale de modification', () => {
    async function openEdit() {
      const user = userEvent.setup()
      renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })
      await user.click(await screen.findByRole('button', { name: /Modifier/ }))
      await screen.findByRole('heading', { name: /Modifier le travailleur/ })
      return user
    }

    it('limite à 50 caractères les numéros de dosimétrie (comme la modale d’inscription)', async () => {
      await openEdit()
      expect(screen.getByLabelText(/N° porteur dosimétrie passive/)).toHaveAttribute('maxLength', '50')
      expect(screen.getByLabelText(/N° dosimétrie opérationnelle/)).toHaveAttribute('maxLength', '50')
    })

    // Lot M (revue sécurité cycle 1) : sélection relâchée hors de la fenêtre ou barre de
    // défilement du fond : la modification en cours n'est pas perdue.
    it('le fond ne ferme la fenêtre que pour un vrai clic à côté', async () => {
      const user = await openEdit()
      const naissance = screen.getByLabelText(/Date de naissance/)
      await user.clear(naissance)
      await user.type(naissance, '16/01/1980')
      const fond = screen.getByRole('heading', { name: /Modifier le travailleur/ }).parentElement!.parentElement!
      expect(fond.className).toMatch(/fixed inset-0/)
      fireEvent.mouseDown(naissance)
      fireEvent.click(fond)
      expect(screen.getByLabelText(/Date de naissance/)).toHaveValue('16/01/1980')
      Object.defineProperty(fond, 'offsetWidth', { configurable: true, value: 1000 })
      Object.defineProperty(fond, 'clientWidth', { configurable: true, value: 985 })
      fireEvent.mouseDown(fond, { clientX: 995 })
      fireEvent.click(fond, { clientX: 995 })
      expect(screen.getByLabelText(/Date de naissance/)).toHaveValue('16/01/1980')
      fireEvent.mouseDown(fond, { clientX: 10 })
      fireEvent.click(fond, { clientX: 10 })
      expect(screen.queryByRole('heading', { name: /Modifier le travailleur/ })).toBeNull()
    })

    it('affiche la date de naissance au format JJ/MM/AAAA', async () => {
      await openEdit()
      expect(screen.getByLabelText(/Date de naissance/)).toHaveValue('15/01/1980')
      expect(screen.getByLabelText(/Date de début d'activité/)).toHaveValue('01/06/2010')
    })

    it('refuse un NSS incomplet avec un message explicite', async () => {
      const user = await openEdit()
      const nss = screen.getByLabelText(/N° sécurité sociale/)
      await user.clear(nss)
      await user.type(nss, '1 85 03 75')
      await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))

      expect(await screen.findByText(/doit comporter 15 chiffres/)).toBeInTheDocument()
      expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('travailleur_update', expect.anything())
    })

    it('envoie le NSS normalisé (sans espaces) et les identifiants nettoyés', async () => {
      const user = await openEdit()
      const nss = screen.getByLabelText(/N° sécurité sociale/)
      await user.clear(nss)
      await user.type(nss, '1 85 03 75 123 456 41')
      const rpps = screen.getByLabelText(/ADELI \/ RPPS/)
      await user.clear(rpps)
      await user.type(rpps, '100 0123 4567')
      await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))

      await waitFor(() => {
        expect(vi.mocked(invoke)).toHaveBeenCalledWith(
          'travailleur_update',
          expect.objectContaining({
            id: 1,
            numeroSecuriteSociale: '185037512345641',
            numeroAdeliRpps: '10001234567',
            dateNaissance: '1980-01-15',
          })
        )
      })
    })

    it('date de naissance jour/mois inversés : message explicite, focus sur le champ', async () => {
      const user = await openEdit()
      await user.clear(screen.getByLabelText(/N° sécurité sociale/))
      const naissance = screen.getByLabelText(/Date de naissance/)
      await user.clear(naissance)
      await user.type(naissance, '03251985')
      await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))

      expect(await screen.findByText(/Jour et mois semblent inversés — saisissez 25\/03\/1985/)).toBeInTheDocument()
      expect(naissance).toHaveFocus()
      expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('travailleur_update', expect.anything())
    })

    it('affiche le message backend traduit et garde la modale ouverte', async () => {
      const base = vi.mocked(invoke).getMockImplementation()!
      vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) =>
        cmd === 'travailleur_update' ? Promise.reject("CHECK constraint failed: fonction IN ('Radiologue')") : base(cmd, args as never))
      try {
        const user = await openEdit()
        // Données de test héritées invalides (NSS à 16 chiffres, ADELI à 8) : on les efface.
        await user.clear(screen.getByLabelText(/N° sécurité sociale/))
        await user.clear(screen.getByLabelText(/ADELI \/ RPPS/))
        await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))
        expect(await screen.findByText(/Impossible d'enregistrer les modifications : valeur non autorisée pour la fonction/)).toBeInTheDocument()
        expect(screen.getByRole('heading', { name: /Modifier le travailleur/ })).toBeInTheDocument()
      } finally {
        vi.mocked(invoke).mockImplementation(base)
      }
    })

    it("refuse une date de début d'activité antérieure aux 14 ans du travailleur", async () => {
      const user = await openEdit()
      const nss = screen.getByLabelText(/N° sécurité sociale/)
      await user.clear(nss)
      const debut = screen.getByLabelText(/Date de début d'activité/)
      await user.clear(debut)
      await user.type(debut, '01/01/1990')
      await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))

      expect(await screen.findByText(/antérieure aux 14 ans du travailleur \(né le 15\/01\/1980\)/)).toBeInTheDocument()
      expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('travailleur_update', expect.anything())
    })
  })
})
