import { describe, it, expect, vi } from 'vitest'
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils'
import userEvent from '@testing-library/user-event'
import { invoke } from '@tauri-apps/api/core'
import TravailleurFiche from '../TravailleurFiche'
import { EditModalDosimetrie } from '../HabilitationTab'
import type {
  Travailleur,
  HabilitationStatus,
  CompetenceTravailleur,
  Appareil,
  CompetenceRef,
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
  statut: 'partielle',
  details: {
    formation_rp_ok: true,
    formation_rp_patients_ok: true,
    dosimetries_ok: false,
    competences_ok: true,
    visite_med_ok: true,
  },
}

const mockCompetences: CompetenceTravailleur[] = [
  {
    id: 1,
    travailleur_id: 1,
    appareil_id: 1,
    competence_ref_id: 1,
    date_validation: '2024-01-15',
    validated: 1,
    date_peremption: null,
  },
  {
    id: 2,
    travailleur_id: 1,
    appareil_id: 1,
    competence_ref_id: 2,
    date_validation: null,
    validated: 0,
    date_peremption: null,
  },
  {
    id: 3,
    travailleur_id: 1,
    appareil_id: 1,
    competence_ref_id: 3,
    date_validation: '2024-02-20',
    validated: 1,
    date_peremption: null,
  },
]

const mockCompetenceRefs: CompetenceRef[] = [
  {
    id: 1,
    libelle: 'Compétence sur fluoroscopie',
    ordre: 1,
    description: null,
    propre_appareil: 1,
    duree_validite_mois: 12,
    duree_alerte_mois: 3,
  },
  {
    id: 2,
    libelle: 'Compétence sur radiographie',
    ordre: 2,
    description: null,
    propre_appareil: 1,
    duree_validite_mois: 24,
    duree_alerte_mois: 3,
  },
  {
    id: 3,
    libelle: 'Compétence sur scanner',
    ordre: 3,
    description: null,
    propre_appareil: 0,
    duree_validite_mois: null,
    duree_alerte_mois: 3,
  },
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
        formation_rp_travailleurs_date: '2024-01-15',
        formation_rp_patients_date: null,
        visite_medicale_date: '2024-06-01',
        visite_medicale_duree_mois: 12,
        visite_medicale_date_peremption: null,
        updated_at: '2025-01-01T00:00:00Z',
        delai_alerte_dosimetrie_passive: null,
        delai_alerte_dosimetrie_op: null,
        delai_alerte_formation_rp_trav: null,
        delai_alerte_formation_rp_pat: null,
        delai_alerte_visite_med: null,
      }
    case 'competence_get_for_travailleur':
      return mockCompetences
    case 'competence_general_get_for_travailleur':
      return []
    case 'competence_list':
      return mockCompetenceRefs
    case 'appareil_list':
      return mockAppareils
    case 'travailleur_appareil_list':
      return [1]
    case 'appareil_competence_list':
      return [1, 2]
    case 'habilitation_config_get':
      return []
    default:
      return null
  }
})

describe('HabilitationTab and Competences', () => {

  it('should display habilitation status with partielle badge', async () => {
    const user = userEvent.setup()
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })

    const habButtons = await screen.findAllByRole('button')
    const habiltationTab = habButtons.find(b => b.textContent?.includes('Habilitation'))
    expect(habiltationTab).toBeTruthy()

    if (habiltationTab) {
      await user.click(habiltationTab)
      await screen.findByText('Partielle')
    }
  })

  it('should verify all 5 habilitation items are present', async () => {
    const user = userEvent.setup()
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })

    const habButtons = await screen.findAllByRole('button')
    const habiltationTab = habButtons.find(b => b.textContent?.includes('Habilitation'))

    if (habiltationTab) {
      await user.click(habiltationTab)
      await screen.findByText('Items d\'habilitation')
      expect(screen.getByText('Formation RP travailleurs')).toBeInTheDocument()
      expect(screen.getByText('Dosimétrie passive')).toBeInTheDocument()
      expect(screen.getByText('Dosimétrie opérationnelle')).toBeInTheDocument()
      expect(screen.getByText('Formation RP patients')).toBeInTheDocument()
      expect(screen.getByText('Visite médicale')).toBeInTheDocument()
    }
  })

  it('should display competences list in formation à l\'utilisation', async () => {
    const user = userEvent.setup()
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })

    const habButtons = await screen.findAllByRole('button')
    const habiltationTab = habButtons.find(b => b.textContent?.includes('Habilitation'))

    if (habiltationTab) {
      await user.click(habiltationTab)
      await screen.findByText('Compétence sur fluoroscopie')
      expect(screen.getByText('Compétence sur radiographie')).toBeInTheDocument()
      expect(screen.getByText('Compétence sur scanner')).toBeInTheDocument()
    }
  })

  it('should display competence toggles for appareil', async () => {
    const user = userEvent.setup()
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })

    const habButtons = await screen.findAllByRole('button')
    const habiltationTab = habButtons.find(b => b.textContent?.includes('Habilitation'))

    if (habiltationTab) {
      await user.click(habiltationTab)
      await screen.findByText('Compétences par appareil')
    }
  })

  it('should call all necessary API methods for habilitation tab', async () => {
    const user = userEvent.setup()
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })

    const habButtons = await screen.findAllByRole('button')
    const habiltationTab = habButtons.find(b => b.textContent?.includes('Habilitation'))

    if (habiltationTab) {
      await user.click(habiltationTab)
      await waitFor(() => {
        expect(vi.mocked(invoke)).toHaveBeenCalledWith('habilitation_compute', {
          travailleurId: 1,
        })
      })
    }
  })
})

describe('HabilitationTab — saisie des dates', () => {
  async function openItem(title: string) {
    const user = userEvent.setup()
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })
    await user.click(await screen.findByRole('button', { name: /Habilitation/ }))
    await screen.findByText("Items d'habilitation")
    await user.click(screen.getByText(title))
    return user
  }

  it('affiche les dates au format JJ/MM/AAAA dans la liste des items', async () => {
    await openItem('Formation RP travailleurs')
    expect(screen.getAllByText(/15\/01\/2024/).length).toBeGreaterThanOrEqual(1)
  })

  it('refuse une date de réalisation dans le futur (formation RP patients)', async () => {
    const user = await openItem('Formation RP patients')
    await screen.findByRole('heading', { name: 'Éditer Formation RP patients' })
    const nextYear = new Date().getFullYear() + 1
    await user.type(screen.getByLabelText(/Date de réalisation/), `0101${nextYear}`)
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))

    expect(await screen.findByText(/ne peut pas être dans le futur/)).toBeInTheDocument()
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('habilitation_update', expect.anything())
  })

  it('refuse un délai d\'alerte hors bornes avec un message explicite', async () => {
    const user = await openItem('Formation RP patients')
    const delai = await screen.findByLabelText(/Délai d'alerte/)
    await user.clear(delai)
    await user.type(delai, '0')
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))

    expect(await screen.findByText(/compris entre 1 et 120 mois/)).toBeInTheDocument()
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('habilitation_update', expect.anything())
  })

  it('enregistre une date saisie en JJ/MM/AAAA au format ISO', async () => {
    const user = await openItem('Formation RP patients')
    await user.type(screen.getByLabelText(/Date de réalisation/), '10/02/2025')
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith(
        'habilitation_update',
        expect.objectContaining({ travailleurId: 1, formationRpPatientsDate: '2025-02-10' })
      )
    })
  })

  it('visite médicale : propose une péremption et refuse une péremption antérieure à la visite', async () => {
    const user = await openItem('Visite médicale')
    await user.click(screen.getByLabelText(/Date de péremption directe/))

    const peremption = screen.getByLabelText(/^Date de péremption\*?$/)
    // visite 01/06/2024 + 12 mois (proposée après synchronisation du champ : on attend le rendu)
    await waitFor(() => expect(peremption).toHaveValue('01/06/2025'))
    expect(screen.getByText(/Proposée automatiquement/)).toBeInTheDocument()

    await user.clear(peremption)
    await user.type(peremption, '01/01/2024')
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))

    expect(await screen.findByText(/doit être postérieure à la date de visite \(01\/06\/2024\)/)).toBeInTheDocument()
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('habilitation_update', expect.anything())
  })
})

describe('HabilitationTab — appareils du travailleur', () => {
  const appelsCompetencesGenerales = () =>
    vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'competence_general_get_for_travailleur').length

  const ouvrirHabilitation = async (attendu: () => Promise<unknown>) => {
    const user = userEvent.setup()
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })
    const boutons = await screen.findAllByRole('button')
    const onglet = boutons.find(b => b.textContent?.includes('Habilitation'))
    await user.click(onglet!)
    await attendu()
    await waitFor(() => expect(appelsCompetencesGenerales()).toBeGreaterThan(0))
    return user
  }

  it('relit les compétences générales après le retrait d\'un appareil (requis selon les appareils)', async () => {
    const user = await ouvrirHabilitation(() => screen.findByTitle('Retirer cet appareil'))
    const avant = appelsCompetencesGenerales()

    await user.click(screen.getByTitle('Retirer cet appareil'))

    await waitFor(() => expect(appelsCompetencesGenerales()).toBeGreaterThan(avant))
  })

  it('relit les compétences générales après l\'ajout d\'un appareil (requis selon les appareils)', async () => {
    const parDefaut = vi.mocked(invoke).getMockImplementation()!
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) =>
      cmd === 'travailleur_appareil_list' ? [] : parDefaut(cmd, args as never))
    try {
      const user = await ouvrirHabilitation(() => screen.findByPlaceholderText('Rechercher un appareil...'))
      const avant = appelsCompetencesGenerales()

      await user.click(screen.getAllByRole('checkbox')[0])
      await user.click(screen.getByRole('button', { name: /^Ajouter \(/ }))

      await waitFor(() => expect(appelsCompetencesGenerales()).toBeGreaterThan(avant))
    } finally {
      vi.mocked(invoke).mockImplementation(parDefaut)
    }
  })
  it('relit les compétences générales même si l\'ajout d\'un des appareils échoue', async () => {
    const parDefaut = vi.mocked(invoke).getMockImplementation()!
    let ajouts = 0
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === 'travailleur_appareil_list') return []
      if (cmd === 'appareil_list') return [...mockAppareils, { ...mockAppareils[0], id: 2, designation: 'Second appareil' }]
      if (cmd === 'travailleur_appareil_add') {
        ajouts += 1
        if (ajouts === 2) throw new Error('refusé')
      }
      return parDefaut(cmd, args as never)
    })
    try {
      const user = await ouvrirHabilitation(() => screen.findByPlaceholderText('Rechercher un appareil...'))
      const avant = appelsCompetencesGenerales()

      const cases = screen.getAllByRole('checkbox')
      await user.click(cases[0])
      await user.click(cases[1])
      await user.click(screen.getByRole('button', { name: /^Ajouter \(/ }))

      await waitFor(() => expect(appelsCompetencesGenerales()).toBeGreaterThan(avant))
      expect(ajouts).toBe(2)
    } finally {
      vi.mocked(invoke).mockImplementation(parDefaut)
    }
  })
  it('ne garde cochés que les appareils non ajoutés après un échec partiel', async () => {
    const parDefaut = vi.mocked(invoke).getMockImplementation()!
    let ajouts = 0
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === 'travailleur_appareil_list') return []
      if (cmd === 'appareil_list') return [...mockAppareils, { ...mockAppareils[0], id: 2, designation: 'Second appareil' }]
      if (cmd === 'travailleur_appareil_add') {
        ajouts += 1
        if (ajouts === 2) throw new Error('refusé')
      }
      return parDefaut(cmd, args as never)
    })
    try {
      const user = await ouvrirHabilitation(() => screen.findByPlaceholderText('Rechercher un appareil...'))
      const cases = screen.getAllByRole('checkbox')
      await user.click(cases[0])
      await user.click(cases[1])

      await user.click(screen.getByRole('button', { name: /^Ajouter \(2/ }))

      expect(await screen.findByRole('button', { name: /^Ajouter \(1/ })).toBeInTheDocument()
    } finally {
      vi.mocked(invoke).mockImplementation(parDefaut)
    }
  })

  it('sans appareil : compétences générales « Non exigées » avec une note (décision C3)', async () => {
    const parDefaut = vi.mocked(invoke).getMockImplementation()!
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) =>
      cmd === 'travailleur_appareil_list' ? [] : parDefaut(cmd, args as never))
    try {
      await ouvrirHabilitation(() => screen.findByPlaceholderText('Rechercher un appareil...'))
      expect(await screen.findByText('Non exigées')).toBeInTheDocument()
      expect(screen.getByText(/exigées dès qu'un appareil est assigné/)).toBeInTheDocument()
      expect(screen.queryByText('Partielle')).not.toBeInTheDocument()
    } finally {
      vi.mocked(invoke).mockImplementation(parDefaut)
    }
  })

  it('avec un appareil : pas de note « Non exigées », bouton de retrait nommé par sa désignation', async () => {
    await ouvrirHabilitation(() => screen.findByTitle('Retirer cet appareil'))
    expect(screen.queryByText('Non exigées')).not.toBeInTheDocument()
    const retrait = screen.getByTitle('Retirer cet appareil')
    expect(retrait).toHaveAttribute('type', 'button')
    expect(retrait).toHaveAccessibleName(`Retirer ${mockAppareils[0].designation}`)
  })

  it('un double clic sur « Ajouter » ajoute une seule fois l appareil', async () => {
    const parDefaut = vi.mocked(invoke).getMockImplementation()!
    let ajouts = 0
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === 'travailleur_appareil_list') return []
      if (cmd === 'travailleur_appareil_add') {
        ajouts += 1
        await new Promise(r => setTimeout(r, 30))
      }
      return parDefaut(cmd, args as never)
    })
    try {
      const user = await ouvrirHabilitation(() => screen.findByPlaceholderText('Rechercher un appareil...'))
      await user.click(screen.getAllByRole('checkbox')[0])
      const ajouter = screen.getByRole('button', { name: /^Ajouter \(/ })
      await user.dblClick(ajouter)
      await waitFor(() => expect(ajouts).toBe(1))
    } finally {
      vi.mocked(invoke).mockImplementation(parDefaut)
    }
  })
})

describe('HabilitationTab — inscription aux dosimétries (sans échéance)', () => {
  async function openDosimetrie(title: 'Dosimétrie passive' | 'Dosimétrie opérationnelle') {
    const user = userEvent.setup()
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })
    await user.click(await screen.findByRole('button', { name: /Habilitation/ }))
    await screen.findByText("Items d'habilitation")
    await user.click(screen.getByText(title))
    await screen.findByRole('heading', { name: title })
    return user
  }

  const appelsDosimetrie = () =>
    vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'habilitation_dosimetrie_set')

  it('les lignes de dosimétrie non inscrites affichent « Non inscrit » sans échéance', async () => {
    const user = userEvent.setup()
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })
    await user.click(await screen.findByRole('button', { name: /Habilitation/ }))
    await screen.findByText("Items d'habilitation")
    expect(screen.getAllByText('Non inscrit — cliquez pour inscrire')).toHaveLength(2)
  })

  it('passive : inscrit le travailleur avec la date en ISO, numéro du fournisseur prérempli et non renvoyé si inchangé', async () => {
    const user = await openDosimetrie('Dosimétrie passive')
    expect(screen.queryByLabelText(/Délai d'alerte/)).toBeNull()

    const numero = screen.getByLabelText(/fournisseur des dosimètres/)
    expect(numero).toHaveValue('DP001')
    const date = screen.getByLabelText(/Date d'inscription/)
    await user.clear(date)
    await user.type(date, '10/02/2025')
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('habilitation_dosimetrie_set', {
        travailleurId: 1,
        typeDosimetrie: 'passive',
        dateInscription: '2025-02-10',
      })
    })
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('habilitation_update', expect.anything())
  })

  it("opérationnelle : enregistre le numéro de l'application de dosimétrie saisi (espaces retirés)", async () => {
    const user = await openDosimetrie('Dosimétrie opérationnelle')
    const numero = screen.getByLabelText(/application de dosimétrie/)
    expect(numero).toHaveValue('')
    await user.type(numero, '  OP-77  ')
    const date = screen.getByLabelText(/Date d'inscription/)
    await user.clear(date)
    await user.type(date, '01/03/2024')
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('habilitation_dosimetrie_set', {
        travailleurId: 1,
        typeDosimetrie: 'operationnelle',
        dateInscription: '2024-03-01',
        numero: 'OP-77',
      })
    })
  })

  it("relit la fiche du travailleur (clé de l'URL) après l'inscription : le numéro y est à jour", async () => {
    const user = await openDosimetrie('Dosimétrie passive')
    const lecturesAvant = vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'travailleur_get').length
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))

    await waitFor(() => expect(appelsDosimetrie()).toHaveLength(1))
    // Deux requêtes lisent le travailleur : la fiche (id de l'URL) et l'onglet (id numérique).
    await waitFor(() => {
      expect(vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === 'travailleur_get').length).toBeGreaterThanOrEqual(lecturesAvant + 2)
    })
  })

  it('le numéro est facultatif : numéro non touché = absent de la commande (inchangé)', async () => {
    const user = await openDosimetrie('Dosimétrie opérationnelle')
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))

    await waitFor(() => expect(appelsDosimetrie()).toHaveLength(1))
    expect(appelsDosimetrie()[0][1]).toMatchObject({ typeDosimetrie: 'operationnelle' })
    expect(appelsDosimetrie()[0][1]).not.toHaveProperty('numero')
    expect((appelsDosimetrie()[0][1] as { dateInscription: string }).dateInscription).toMatch(/^\d{4}-\d{2}-\d{2}$/)
  })

  it("un rafraîchissement des données pendant la saisie n'écrase pas la saisie en cours", async () => {
    const user = userEvent.setup()
    const hab = { dosimetrie_passive_date: null, dosimetrie_operationnelle_date: null } as never
    const ui = (numero: string) => (
      <EditModalDosimetrie
        isOpen
        onClose={() => {}}
        travailleur={{ ...mockTravailleur, numero_porteur_dosimetrie_passive: numero }}
        habilitation={hab}
        type="passive"
      />
    )
    const { rerender } = renderWithProviders(ui('DP001'))
    const champ = screen.getByLabelText(/fournisseur des dosimètres/)
    await user.clear(champ)
    await user.type(champ, 'SAISIE')
    rerender(ui('AUTRE'))
    expect(screen.getByLabelText(/fournisseur des dosimètres/)).toHaveValue('SAISIE')
  })

  it("la modale de dosimétrie place le focus dans le champ date à l'ouverture", async () => {
    await openDosimetrie('Dosimétrie passive')
    expect(screen.getByLabelText(/Date d'inscription/)).toHaveFocus()
  })

  it('un numéro vidé est envoyé vide (effacé)', async () => {
    const user = await openDosimetrie('Dosimétrie passive')
    await user.clear(screen.getByLabelText(/fournisseur des dosimètres/))
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))

    await waitFor(() => expect(appelsDosimetrie()).toHaveLength(1))
    expect(appelsDosimetrie()[0][1]).toMatchObject({ typeDosimetrie: 'passive', numero: '' })
  })

  it('le champ numéro est limité en longueur et la ligne non inscrite propose « Inscrire »', async () => {
    const user = await openDosimetrie('Dosimétrie passive')
    expect(screen.getByLabelText(/fournisseur des dosimètres/)).toHaveAttribute('maxLength', '50')
    await user.click(screen.getByRole('button', { name: 'Annuler' }))
    expect(screen.getAllByText('Inscrire')).toHaveLength(2)
  })

  it("refuse une date d'inscription dans le futur", async () => {
    const user = await openDosimetrie('Dosimétrie passive')
    const date = screen.getByLabelText(/Date d'inscription/)
    await user.clear(date)
    await user.type(date, `0101${new Date().getFullYear() + 1}`)
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))

    expect(await screen.findByText(/ne peut pas être dans le futur/)).toBeInTheDocument()
    expect(appelsDosimetrie()).toHaveLength(0)
  })

  it("refuse une date d'inscription vide", async () => {
    const user = await openDosimetrie('Dosimétrie passive')
    await user.clear(screen.getByLabelText(/Date d'inscription/))
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))

    expect(await screen.findByText(/La date d'inscription est obligatoire/)).toBeInTheDocument()
    expect(appelsDosimetrie()).toHaveLength(0)
  })

  it("modaleDosimetrie_nouvelleInscription_aucuneOptionNonInscritEtInscriptionDefinitiveAnnoncee", async () => {
    await openDosimetrie('Dosimétrie passive')

    expect(screen.queryByRole('radio')).toBeNull()
    expect(screen.queryByLabelText('Non inscrit')).toBeNull()
    expect(screen.getByText(/L'inscription est définitive/)).toBeInTheDocument()
  })

  it("l'enregistrement d'une formation n'envoie plus les dates de dosimétrie", async () => {
    const user = userEvent.setup()
    renderWithProviders(<TravailleurFiche />, { route: '/travailleurs/1' })
    await user.click(await screen.findByRole('button', { name: /Habilitation/ }))
    await screen.findByText("Items d'habilitation")
    await user.click(screen.getByText('Formation RP patients'))
    await user.type(await screen.findByLabelText(/Date de réalisation/), '10/02/2025')
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))

    await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith('habilitation_update', expect.anything()))
    const args = vi.mocked(invoke).mock.calls.find(([cmd]) => cmd === 'habilitation_update')![1] as Record<string, unknown>
    expect(args).not.toHaveProperty('dosimetriePassiveDate')
    expect(args).not.toHaveProperty('dosimetrieOperationnelleDate')
  })

  it("affiche l'erreur du serveur sans fermer la fenêtre", async () => {
    const base = vi.mocked(invoke).getMockImplementation()!
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
      if (cmd === 'habilitation_dosimetrie_set') throw 'Impossible d\'enregistrer la dosimétrie : le travailleur n\'existe plus. Rechargez la page.'
      return base(cmd, args as never)
    })
    try {
      const user = await openDosimetrie('Dosimétrie passive')
        await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))
      expect(await screen.findByText(/le travailleur n'existe plus/)).toBeInTheDocument()
      expect(screen.getByRole('heading', { name: 'Dosimétrie passive' })).toBeInTheDocument()
    } finally {
      vi.mocked(invoke).mockImplementation(base)
    }
  })
})
