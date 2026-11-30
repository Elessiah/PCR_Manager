import { describe, it, expect, vi, beforeEach } from 'vitest'
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils'
import { within } from '@testing-library/react'
import { invoke } from '@tauri-apps/api/core'
import userEvent from '@testing-library/user-event'
import CompetencesList, { validateCompetence } from '../CompetencesList'
import type { CompetenceRef } from '../../../types/domain'

const mockCompetences: CompetenceRef[] = [
  {
    id: 1,
    libelle: 'Mise sous tension de l\'appareil',
    ordre: 1,
    description: 'Procédure sécurisée',
    propre_appareil: 1,
    duree_validite_mois: 12,
    duree_alerte_mois: 3,
  },
  {
    id: 2,
    libelle: 'Mise en marche de l\'appareil',
    ordre: 2,
    description: null,
    propre_appareil: 1,
    duree_validite_mois: 24,
    duree_alerte_mois: 3,
  },
  {
    id: 3,
    libelle: 'Enregistrement patient',
    ordre: 0,
    description: null,
    propre_appareil: 0,
    duree_validite_mois: null,
    duree_alerte_mois: 3,
  },
]

vi.mocked(invoke).mockImplementation(async (cmd: string) => {
  switch (cmd) {
    case 'competence_list':
      return mockCompetences
    case 'competence_ref_create':
      return {
        id: 99,
        libelle: 'Nouvelle compétence',
        ordre: 10,
        description: null,
        propre_appareil: 1,
        duree_validite_mois: null,
        duree_alerte_mois: 3,
      }
    case 'competence_ref_update':
      return undefined
    case 'competence_ref_delete':
      return undefined
    default:
      return null
  }
})

describe('CompetencesList', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'competence_list':
          return mockCompetences
        case 'competence_ref_create':
          return {
            id: 99,
            libelle: 'Nouvelle compétence',
            ordre: 10,
            description: null,
            propre_appareil: 1,
            duree_validite_mois: null,
            duree_alerte_mois: 3,
          }
        case 'competence_ref_update':
          return undefined
        case 'competence_ref_delete':
          return undefined
        default:
          return null
      }
    })
  })

  it('affiche la liste triée alphabétiquement', async () => {
    renderWithProviders(<CompetencesList />, { route: '/competences' })

    await waitFor(() => {
      expect(screen.getByText('Mise sous tension de l\'appareil')).toBeInTheDocument()
    })

    const rows = screen.getAllByRole('row')
    // Row 0 = header, rows 1..3 = data, triés alphabétiquement
    // Enregistrement patient -> Mise en marche -> Mise sous tension
    expect(rows[1]).toHaveTextContent('Enregistrement patient')
    expect(rows[2]).toHaveTextContent('Mise en marche de l\'appareil')
    expect(rows[3]).toHaveTextContent('Mise sous tension de l\'appareil')
  })

  it('affiche un message quand la liste est vide', async () => {
    vi.mocked(invoke).mockResolvedValueOnce([])
    renderWithProviders(<CompetencesList />, { route: '/competences' })

    await waitFor(() => {
      expect(screen.getByText(/aucune compétence/i)).toBeInTheDocument()
    })
  })

  it('clic sur Ajouter ouvre la modale avec un champ libellé', async () => {
    const user = userEvent.setup()
    renderWithProviders(<CompetencesList />, { route: '/competences' })

    await waitFor(() => screen.getByText('Mise sous tension de l\'appareil'))

    await user.click(screen.getByRole('button', { name: /ajouter une compétence/i }))

    expect(screen.getByLabelText(/libellé/i)).toBeInTheDocument()
  })

  it('submit création appelle competence_ref_create avec les bons args', async () => {
    const user = userEvent.setup()
    renderWithProviders(<CompetencesList />, { route: '/competences' })

    await waitFor(() => screen.getByText('Mise sous tension de l\'appareil'))

    await user.click(screen.getByRole('button', { name: /ajouter une compétence/i }))
    await user.type(screen.getByLabelText(/libellé/i), 'Test compétence')
    // Cocher Permanente pour rendre la durée non requise
    await user.click(screen.getByLabelText(/permanente/i))
    await user.click(screen.getByRole('button', { name: /^ajouter$/i }))

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('competence_ref_create', expect.objectContaining({
        libelle: 'Test compétence',
      }))
    })
  })

  it('clic Éditer ouvre la modale pré-remplie et appelle competence_ref_update', async () => {
    const user = userEvent.setup()
    renderWithProviders(<CompetencesList />, { route: '/competences' })

    await waitFor(() => screen.getByText('Enregistrement patient'))

    const editButtons = screen.getAllByRole('button', { name: /éditer/i })
    await user.click(editButtons[0])

    const libelleInput = screen.getByLabelText(/libellé/i) as HTMLInputElement
    expect(libelleInput.value).toBeTruthy()

    await user.click(screen.getByRole('button', { name: /enregistrer/i }))

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('competence_ref_update', expect.objectContaining({
        libelle: expect.any(String),
      }))
    })
  })

  it('clic Supprimer ouvre la modale de confirmation et appelle competence_ref_delete', async () => {
    const user = userEvent.setup()
    renderWithProviders(<CompetencesList />, { route: '/competences' })

    await waitFor(() => screen.getByText('Enregistrement patient'))

    const deleteButtons = screen.getAllByRole('button', { name: /supprimer/i })
    await user.click(deleteButtons[0])

    const confirmText = screen.getByText(/supprimée définitivement/i)
    expect(confirmText).toBeInTheDocument()

    // Click the confirm button inside the modal (not the row-level delete buttons)
    const modal = confirmText.closest('div[class*="max-w"]') as HTMLElement
    await user.click(within(modal).getByRole('button', { name: /^supprimer$/i }))

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('competence_ref_delete', expect.objectContaining({
        id: expect.any(Number),
      }))
    })
  })

  it('validation : durée manquante, alerte > durée et doublon de libellé sont expliqués sous les champs', async () => {
    const user = userEvent.setup()
    renderWithProviders(<CompetencesList />, { route: '/competences' })
    await waitFor(() => screen.getByText('Enregistrement patient'))

    await user.click(screen.getByRole('button', { name: /ajouter une compétence/i }))
    await user.type(screen.getByLabelText(/libellé/i), '  enregistrement PATIENT ')
    await user.click(screen.getByRole('button', { name: /^ajouter$/i }))

    expect(await screen.findByText(/Une compétence porte déjà ce libellé/)).toBeInTheDocument()
    expect(screen.getByText(/Indiquez la durée de validité en mois/)).toBeInTheDocument()

    await user.type(screen.getByLabelText(/Durée de validité \(mois\)/), '2')
    expect(screen.getByText(/L'alerte \(3 mois\) ne peut pas dépasser la durée de validité \(2 mois\)/)).toBeInTheDocument()
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('competence_ref_create', expect.anything())
  })

  it('affiche l\'erreur backend traduite (rejet en chaîne)', async () => {
    const user = userEvent.setup()
    const base = vi.mocked(invoke).getMockImplementation()!
    vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) =>
      cmd === 'competence_ref_create' ? Promise.reject('UNIQUE constraint failed: competence_ref.ordre') : base(cmd, args as never))
    renderWithProviders(<CompetencesList />, { route: '/competences' })
    await waitFor(() => screen.getByText('Enregistrement patient'))

    await user.click(screen.getByRole('button', { name: /ajouter une compétence/i }))
    await user.type(screen.getByLabelText(/libellé/i), 'Nouvelle')
    await user.click(screen.getByLabelText(/permanente/i))
    await user.click(screen.getByRole('button', { name: /^ajouter$/i }))

    expect(await screen.findByText(/Impossible d'ajouter la compétence : cette valeur existe déjà : l'ordre doit être unique/)).toBeInTheDocument()
  })
})

describe('CompetencesList — badges et formulaire', () => {
  beforeEach(() => {
    vi.clearAllMocks()
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === 'competence_list') return mockCompetences
      return null
    })
  })

  it('badge « Par appareil » / « Générale » avec une explication au survol (plus de « Propre »)', async () => {
    renderWithProviders(<CompetencesList />, { route: '/competences' })
    await waitFor(() => screen.getByText('Enregistrement patient'))

    const parAppareil = screen.getAllByText('Par appareil')
    expect(parAppareil).toHaveLength(2)
    expect(parAppareil[0]).toHaveAttribute('title', 'Validée appareil par appareil pour chaque travailleur')
    const generale = screen.getByText('Générale')
    expect(generale.getAttribute('title')).toMatch(/une seule fois par travailleur/)
    expect(screen.queryByText('Propre')).not.toBeInTheDocument()

    const rowGenerale = screen.getByText('Enregistrement patient').closest('tr')!
    expect(within(rowGenerale).getByText('Générale')).toBeInTheDocument()
  })

  it('création : envoie le libellé nettoyé, compétence générale, durée/alerte en nombres et ordre suivant', async () => {
    const user = userEvent.setup()
    renderWithProviders(<CompetencesList />, { route: '/competences' })
    await waitFor(() => screen.getByText('Enregistrement patient'))

    await user.click(screen.getByRole('button', { name: /ajouter une compétence/i }))
    await user.type(screen.getByLabelText(/libellé/i), '  Contrôle des protections  ')
    await user.click(screen.getByLabelText(/Propre à l'appareil/))
    await user.type(screen.getByLabelText(/Durée de validité \(mois\)/), '3a6')
    expect(screen.getByLabelText(/Durée de validité \(mois\)/)).toHaveValue('36')
    await user.click(screen.getByRole('button', { name: /^ajouter$/i }))

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('competence_ref_create', {
        libelle: 'Contrôle des protections',
        ordre: 3,
        description: null,
        propreAppareil: 0,
        dureeValiditeMois: 36,
        dureeAlerteMois: 3,
      })
    })
  })

  it('permanente : durée null et alerte 0', async () => {
    const user = userEvent.setup()
    renderWithProviders(<CompetencesList />, { route: '/competences' })
    await waitFor(() => screen.getByText('Enregistrement patient'))

    await user.click(screen.getByRole('button', { name: /ajouter une compétence/i }))
    await user.type(screen.getByLabelText(/libellé/i), 'Permanente test')
    await user.type(screen.getByLabelText(/Description/), ' Savoir arrêter ')
    await user.click(screen.getByLabelText(/permanente/i))
    expect(screen.queryByLabelText(/Durée de validité \(mois\)/)).not.toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: /^ajouter$/i }))

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('competence_ref_create', expect.objectContaining({
        libelle: 'Permanente test', description: 'Savoir arrêter', propreAppareil: 1, dureeValiditeMois: null, dureeAlerteMois: 0,
      }))
    })
  })

  it('libellé vide : message explicite et focus sur le champ', async () => {
    const user = userEvent.setup()
    renderWithProviders(<CompetencesList />, { route: '/competences' })
    await waitFor(() => screen.getByText('Enregistrement patient'))
    await user.click(screen.getByRole('button', { name: /ajouter une compétence/i }))
    await user.type(screen.getByLabelText(/libellé/i), '   ')
    await user.click(screen.getByLabelText(/permanente/i))
    await user.click(screen.getByRole('button', { name: /^ajouter$/i }))
    expect(await screen.findByText(/Le libellé est obligatoire/)).toBeInTheDocument()
    expect(screen.getByLabelText(/libellé/i)).toHaveFocus()
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('competence_ref_create', expect.anything())
  })

  it('modification : garder son propre libellé n\'est pas un doublon, et l\'ordre est conservé', async () => {
    const user = userEvent.setup()
    renderWithProviders(<CompetencesList />, { route: '/competences' })
    await waitFor(() => screen.getByText('Enregistrement patient'))
    const row = screen.getByText('Mise sous tension de l\'appareil').closest('tr')!
    await user.click(within(row).getByRole('button', { name: /éditer/i }))
    expect(screen.getByLabelText(/libellé/i)).toHaveValue('Mise sous tension de l\'appareil')
    expect(screen.getByLabelText(/Durée de validité \(mois\)/)).toHaveValue('12')
    await user.click(screen.getByRole('button', { name: /enregistrer/i }))

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('competence_ref_update', expect.objectContaining({
        id: 1, ordre: 1, libelle: 'Mise sous tension de l\'appareil', propreAppareil: 1, dureeValiditeMois: 12, dureeAlerteMois: 3,
      }))
    })
    expect(screen.queryByText(/Une compétence porte déjà ce libellé/)).not.toBeInTheDocument()
  })

  it('suppression : erreur backend traduite dans la modale de confirmation', async () => {
    const user = userEvent.setup()
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === 'competence_list') return mockCompetences
      if (cmd === 'competence_ref_delete') return Promise.reject('FOREIGN KEY constraint failed')
      return null
    })
    renderWithProviders(<CompetencesList />, { route: '/competences' })
    await waitFor(() => screen.getByText('Enregistrement patient'))
    await user.click(screen.getAllByRole('button', { name: /supprimer/i })[0])
    const modal = screen.getByText(/supprimée définitivement/i).closest('div[class*="max-w"]') as HTMLElement
    await user.click(within(modal).getByRole('button', { name: /^supprimer$/i }))
    expect(await within(modal).findByText(/Impossible de supprimer cette compétence : opération impossible/)).toBeInTheDocument()
  })
})

describe('validateCompetence', () => {
  const base = { libelle: 'Test', permanente: false, dureeMois: '12', alerteMois: '3' }
  it('accepte une saisie correcte', () => {
    expect(validateCompetence(base)).toEqual({})
  })
  it('permanente : pas de contrôle sur les durées', () => {
    expect(validateCompetence({ ...base, permanente: true, dureeMois: '', alerteMois: '' })).toEqual({})
  })
  it('refuse une durée nulle ou trop grande', () => {
    expect(validateCompetence({ ...base, dureeMois: '0' }).dureeMois).toMatch(/entre 1 et 600/)
    expect(validateCompetence({ ...base, dureeMois: '9999' }).dureeMois).toMatch(/entre 1 et 600/)
  })
  it('refuse une alerte nulle', () => {
    expect(validateCompetence({ ...base, alerteMois: '0' }).alerteMois).toMatch(/au moins 1/)
  })
})
