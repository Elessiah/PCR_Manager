import { describe, it, expect, vi, beforeEach } from 'vitest'
import { renderWithProviders, screen, waitFor, fireEvent } from '../../../test/test-utils'
import { invoke } from '@tauri-apps/api/core'
import userEvent from '@testing-library/user-event'
import TravailleursList from '../TravailleursList'

vi.mock('@tauri-apps/api/core')

describe('TravailleursList - Add Modal', () => {
  beforeEach(() => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === 'travailleur_list') {
        return []
      }
      if (cmd === 'travailleur_create') {
        return 1
      }
      return null
    })
  })

  it('opens modal when add button is clicked', async () => {
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })

    const addButton = screen.getByRole('button', { name: /Ajouter un travailleur/i })
    await userEvent.click(addButton)

    const modal = screen.getByRole('heading', { name: /Ajouter un travailleur/i })
    expect(modal).toBeInTheDocument()
  })

  // Lot M (revue sécurité cycle 1) : une sélection de texte relâchée hors de la fenêtre, ou la
  // barre de défilement du fond, ne doivent pas fermer le formulaire et perdre la saisie.
  it('le fond ne ferme la fenêtre que pour un vrai clic à côté', async () => {
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })
    await userEvent.click(screen.getByRole('button', { name: /Ajouter un travailleur/i }))
    const nom = screen.getByPlaceholderText('Dupont')
    await userEvent.type(nom, 'Martin')
    const fond = screen.getByRole('heading', { name: /Ajouter un travailleur/i }).parentElement!.parentElement!
    expect(fond.className).toMatch(/fixed inset-0/)
    fireEvent.mouseDown(nom)
    fireEvent.click(fond)
    expect(screen.getByPlaceholderText('Dupont')).toHaveValue('Martin')
    Object.defineProperty(fond, 'offsetWidth', { configurable: true, value: 1000 })
    Object.defineProperty(fond, 'clientWidth', { configurable: true, value: 985 })
    fireEvent.mouseDown(fond, { clientX: 995 })
    fireEvent.click(fond, { clientX: 995 })
    expect(screen.getByPlaceholderText('Dupont')).toHaveValue('Martin')
    fireEvent.mouseDown(fond, { clientX: 10 })
    fireEvent.click(fond, { clientX: 10 })
    expect(screen.queryByRole('heading', { name: /Ajouter un travailleur/i })).toBeNull()
  })

  it('calls travailleur_create on valid form submission', async () => {
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })

    const addButton = screen.getByRole('button', { name: /Ajouter un travailleur/i })
    await userEvent.click(addButton)

    const nomInput = screen.getByPlaceholderText('Dupont')
    const prenomInput = screen.getByPlaceholderText('Jean')
    const submitButton = screen.getByRole('button', { name: /Ajouter$/i })

    await userEvent.type(nomInput, 'Dupont')
    await userEvent.type(prenomInput, 'Jean')
    await userEvent.click(submitButton)

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith(
        'travailleur_create',
        expect.objectContaining({
          etablissementId: 1,
          nom: 'Dupont',
          prenom: 'Jean',
        })
      )
    })
  })

  it('shows an explicit error and does not submit when nom is empty', async () => {
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })

    await userEvent.click(screen.getByRole('button', { name: /Ajouter un travailleur/i }))
    await userEvent.type(screen.getByPlaceholderText('Jean'), 'Jean')
    await userEvent.click(screen.getByRole('button', { name: /Ajouter$/i }))

    expect(await screen.findByText(/Le nom est obligatoire/)).toBeInTheDocument()
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('travailleur_create', expect.anything())
    // Focus placé sur le premier champ en erreur
    expect(screen.getByPlaceholderText('Dupont')).toHaveFocus()
  })

  it('shows an explicit error and does not submit when prenom is empty', async () => {
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })

    await userEvent.click(screen.getByRole('button', { name: /Ajouter un travailleur/i }))
    await userEvent.type(screen.getByPlaceholderText('Dupont'), 'Dupont')
    await userEvent.click(screen.getByRole('button', { name: /Ajouter$/i }))

    expect(await screen.findByText(/Le prénom est obligatoire/)).toBeInTheDocument()
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('travailleur_create', expect.anything())
  })

  it('clears the error as soon as the field is corrected', async () => {
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })

    await userEvent.click(screen.getByRole('button', { name: /Ajouter un travailleur/i }))
    await userEvent.click(screen.getByRole('button', { name: /Ajouter$/i }))
    expect(await screen.findByText(/Le nom est obligatoire/)).toBeInTheDocument()

    await userEvent.type(screen.getByPlaceholderText('Dupont'), 'D')
    expect(screen.queryByText(/Le nom est obligatoire/)).not.toBeInTheDocument()
  })

  it('accepts a French birth date (JJ/MM/AAAA) and sends it as ISO', async () => {
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })

    await userEvent.click(screen.getByRole('button', { name: /Ajouter un travailleur/i }))
    await userEvent.type(screen.getByPlaceholderText('Dupont'), 'Dupont')
    await userEvent.type(screen.getByPlaceholderText('Jean'), 'Jean')
    await userEvent.type(screen.getByLabelText(/Date de naissance/), '15031985')
    expect(screen.getByLabelText(/Date de naissance/)).toHaveValue('15/03/1985')
    await userEvent.click(screen.getByRole('button', { name: /Ajouter$/i }))

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith(
        'travailleur_create',
        expect.objectContaining({ dateNaissance: '1985-03-15' })
      )
    })
  })

  it('rejects an implausible birth date with a clear message', async () => {
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })

    await userEvent.click(screen.getByRole('button', { name: /Ajouter un travailleur/i }))
    await userEvent.type(screen.getByPlaceholderText('Dupont'), 'Dupont')
    await userEvent.type(screen.getByPlaceholderText('Jean'), 'Jean')
    const year = new Date().getFullYear() - 2
    await userEvent.type(screen.getByLabelText(/Date de naissance/), `0101${year}`)
    await userEvent.click(screen.getByRole('button', { name: /Ajouter$/i }))

    expect(await screen.findByText(/moins de 14 ans/)).toBeInTheDocument()
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('travailleur_create', expect.anything())
  })

  it('validates email/phone and normalizes them before sending', async () => {
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })

    await userEvent.click(screen.getByRole('button', { name: /Ajouter un travailleur/i }))
    await userEvent.type(screen.getByPlaceholderText('Dupont'), 'Dupont')
    await userEvent.type(screen.getByPlaceholderText('Jean'), 'Jean')
    const email = screen.getByLabelText(/Email/)
    await userEvent.type(email, 'jean.dupont')
    await userEvent.click(screen.getByRole('button', { name: /Ajouter$/i }))
    expect(await screen.findByText(/Il manque le « @ »/)).toBeInTheDocument()

    await userEvent.clear(email)
    await userEvent.type(email, '  Jean.Dupont@Clinique.FR ')
    await userEvent.type(screen.getByLabelText(/Téléphone/), '0612345678')
    await userEvent.click(screen.getByRole('button', { name: /Ajouter$/i }))

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith(
        'travailleur_create',
        expect.objectContaining({ email: 'jean.dupont@clinique.fr', telephone: '06 12 34 56 78' })
      )
    })
  })

  it('displays the backend error message instead of a generic one', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      if (cmd === 'travailleur_list') return []
      if (cmd === 'travailleur_create') throw 'Email invalide'
      return null
    })
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })

    await userEvent.click(screen.getByRole('button', { name: /Ajouter un travailleur/i }))
    await userEvent.type(screen.getByPlaceholderText('Dupont'), 'Dupont')
    await userEvent.type(screen.getByPlaceholderText('Jean'), 'Jean')
    await userEvent.click(screen.getByRole('button', { name: /Ajouter$/i }))

    expect(await screen.findByText(/Impossible de créer le travailleur : adresse email invalide/)).toBeInTheDocument()
  })

  it('closes modal on successful submission', async () => {
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })

    const addButton = screen.getByRole('button', { name: /Ajouter un travailleur/i })
    await userEvent.click(addButton)

    const nomInput = screen.getByPlaceholderText('Dupont')
    const prenomInput = screen.getByPlaceholderText('Jean')
    const submitButton = screen.getByRole('button', { name: /Ajouter$/i })

    await userEvent.type(nomInput, 'Dupont')
    await userEvent.type(prenomInput, 'Jean')
    await userEvent.click(submitButton)

    await waitFor(() => {
      const modal = screen.queryByRole('heading', { name: /Ajouter un travailleur/i })
      expect(modal).not.toBeInTheDocument()
    })
  })

  it('includes optional fields in API call when provided', async () => {
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })

    const addButton = screen.getByRole('button', { name: /Ajouter un travailleur/i })
    await userEvent.click(addButton)

    const nomInput = screen.getByPlaceholderText('Dupont')
    const prenomInput = screen.getByPlaceholderText('Jean')
    const fonctionSelect = screen.getByRole('combobox', { name: /Fonction/i })
    const submitButton = screen.getByRole('button', { name: /Ajouter$/i })

    await userEvent.type(nomInput, 'Dupont')
    await userEvent.type(prenomInput, 'Jean')
    await userEvent.selectOptions(fonctionSelect, 'Cardiologue')
    await userEvent.click(submitButton)

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith(
        'travailleur_create',
        expect.objectContaining({
          etablissementId: 1,
          nom: 'Dupont',
          prenom: 'Jean',
          fonction: 'Cardiologue',
        })
      )
    })
  })
})
