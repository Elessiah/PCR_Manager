// Fuseau forcé : c'est avec Europe/Paris que l'ancien calcul d'échéance
// (new Date(iso) + setMonth + toISOString) donnait 14/07 au lieu de 15/07.
process.env.TZ = 'Europe/Paris'

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest'
import { renderWithProviders, screen, waitFor, fireEvent } from '../../../test/test-utils'
import { within } from '@testing-library/react'
import userEvent from '@testing-library/user-event'
import { invoke } from '@tauri-apps/api/core'
import HabilitationTab from '../HabilitationTab'
import type { Habilitation, FormationAppareil, Appareil, Evaluation } from '../../../types/domain'

// « Aujourd'hui » déterministe : 01/03/2026 (seule Date est simulée, les timers restent réels).
const TODAY = new Date('2026-03-01T10:00:00')

function hab(overrides: Partial<Habilitation> = {}): Habilitation {
  return {
    id: 1,
    travailleur_id: 1,
    dosimetrie_passive_date: null,
    dosimetrie_operationnelle_date: null,
    formation_rp_travailleurs_date: null,
    formation_rp_patients_date: null,
    visite_medicale_date: null,
    visite_medicale_date_peremption: null,
    visite_medicale_duree_mois: null,
    updated_at: '2026-01-01T00:00:00Z',
    delai_alerte_dosimetrie_passive: null,
    delai_alerte_dosimetrie_op: null,
    delai_alerte_formation_rp_trav: null,
    delai_alerte_formation_rp_pat: null,
    delai_alerte_visite_med: null,
    ...overrides,
  }
}

const appareil: Appareil = {
  id: 5, etablissement_id: 1, designation: 'Panoramique Salle 2', marque: null, modele: null, numero_serie: null,
  type_: null, annee_mise_en_service: null, lieu_utilisation: null, utilisation_partagee: 0,
  tension_nominale_kv: null, intensite_maximale_ma: null, created_at: '', updated_at: '',
}

interface Setup {
  habilitation?: Habilitation
  evaluations?: Evaluation[]
  formations?: FormationAppareil[]
  overrides?: Record<string, (args: unknown) => unknown>
}

function setup({ habilitation = hab(), evaluations = [], formations = [], overrides = {} }: Setup = {}) {
  vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
    if (overrides[cmd]) return overrides[cmd](args)
    switch (cmd) {
      case 'habilitation_compute':
        return { statut: 'partielle', details: { formation_rp_ok: false, formation_rp_patients_ok: false, dosimetries_ok: false, competences_ok: false, visite_med_ok: true } }
      case 'habilitation_get_for_travailleur': return habilitation
      case 'travailleur_get': return { id: 1, nom: 'Dupont', prenom: 'Marie' }
      case 'appareil_list': return [appareil]
      case 'travailleur_appareil_list': return [5]
      case 'evaluation_list_for_travailleur': return evaluations
      case 'formation_list_for_travailleur': return formations
      case 'habilitation_config_get': return []
      default: return null
    }
  })
  const user = userEvent.setup()
  renderWithProviders(<HabilitationTab travailleurId={1} />, { route: '/travailleurs/1' })
  return user
}

function itemRow(title: string): HTMLElement {
  const row = screen.getByText(title).closest('[role="button"]')
  if (!row) throw new Error(`ligne ${title} introuvable`)
  return row as HTMLElement
}

function callsOf(cmd: string) {
  return vi.mocked(invoke).mock.calls.filter(([c]) => c === cmd)
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] })
  vi.setSystemTime(TODAY)
})

afterEach(() => {
  vi.useRealTimers()
})

describe('HabilitationTab — lignes des items', () => {
  it('affiche « Réalisé le … · échéance le … » et la visite 15/01/2026 + 6 mois tombe le 15/07/2026', async () => {
    setup({
      habilitation: hab({
        visite_medicale_date: '2026-01-15',
        visite_medicale_duree_mois: 6,
        dosimetrie_passive_date: '2025-03-10',
      }),
    })
    await screen.findByText("Items d'habilitation")

    expect(itemRow('Visite médicale')).toHaveTextContent('Réalisé le 15/01/2026 · échéance le 15/07/2026')
    expect(itemRow('Visite médicale')).not.toHaveTextContent('14/07/2026')
    expect(itemRow('Dosimétrie passive')).toHaveTextContent('Inscrit le 10/03/2025 · numéro non renseigné')
    expect(itemRow('Dosimétrie passive')).not.toHaveTextContent('échéance')
    expect(itemRow('Dosimétrie opérationnelle')).toHaveTextContent('Non inscrit — cliquez pour inscrire')
  })

  it('item jamais saisi : « Non renseigné — cliquez pour saisir la date », sans « Réalisé le »', async () => {
    setup()
    await screen.findByText("Items d'habilitation")
    const row = itemRow('Formation RP patients')
    expect(row).toHaveTextContent('Non renseigné — cliquez pour saisir la date')
    expect(row).not.toHaveTextContent('Réalisé le')
    expect(row).not.toHaveTextContent('échéance')
  })

  it('chaque ligne est un bouton focusable, activable avec Entrée et Espace', async () => {
    setup()
    await screen.findByText("Items d'habilitation")

    const dosi = itemRow('Dosimétrie passive')
    expect(dosi).toHaveAttribute('tabindex', '0')
    dosi.focus()
    fireEvent.keyDown(dosi, { key: 'Enter' })
    expect(await screen.findByRole('heading', { name: 'Dosimétrie passive' })).toBeInTheDocument()
    fireEvent.keyDown(window, { key: 'Escape' })
    await waitFor(() => expect(screen.queryByRole('heading', { name: 'Dosimétrie passive' })).not.toBeInTheDocument())

    fireEvent.keyDown(itemRow('Visite médicale'), { key: ' ' })
    expect(await screen.findByRole('heading', { name: 'Éditer Visite médicale' })).toBeInTheDocument()
  })

  it("modales d'édition (date, visite médicale, délai d'alerte) : dialogue nommé par son titre", async () => {
    const user = setup()
    await screen.findByText("Items d'habilitation")

    await user.click(itemRow('Formation RP patients'))
    const dosi = screen.getByRole('dialog', { name: 'Éditer Formation RP patients' })
    expect(dosi).toHaveAttribute('aria-modal', 'true')
    const delai = within(dosi).getByLabelText(/Délai d'alerte/)
    await user.clear(delai)
    await user.type(delai, '4')
    await user.click(within(dosi).getByRole('button', { name: /^Enregistrer$/ }))
    const confirmation = await screen.findByRole('dialog', { name: "Délai d'alerte modifié" })
    expect(within(confirmation).getByRole('button', { name: 'Fermer' })).toBeInTheDocument()
    await user.click(within(confirmation).getByRole('button', { name: 'Fermer' }))
    fireEvent.keyDown(window, { key: 'Escape' })

    await user.click(itemRow('Visite médicale'))
    expect(await screen.findByRole('dialog', { name: 'Éditer Visite médicale' })).toHaveAttribute('aria-modal', 'true')
  })

  it('envoi refusé : le focus va sur le premier champ en erreur (date de réalisation, date de visite)', async () => {
    const user = setup()
    await screen.findByText("Items d'habilitation")

    await user.click(itemRow('Formation RP patients'))
    const dosi = screen.getByRole('dialog', { name: 'Éditer Formation RP patients' })
    const date = within(dosi).getByLabelText(/Date de réalisation/)
    await user.type(date, '30/02/2026')
    await user.click(within(dosi).getByRole('button', { name: /^Enregistrer$/ }))
    await waitFor(() => expect(date).toHaveFocus())
    expect(date).toHaveAttribute('aria-invalid', 'true')
    fireEvent.keyDown(window, { key: 'Escape' })

    await user.click(itemRow('Visite médicale'))
    const visite = screen.getByRole('dialog', { name: 'Éditer Visite médicale' })
    const dateVisite = within(visite).getByLabelText(/Date de visite/)
    await user.clear(dateVisite)
    await user.click(within(visite).getByRole('button', { name: /^Enregistrer$/ }))
    await waitFor(() => expect(dateVisite).toHaveFocus())
  })

  it('une autre touche n\'ouvre pas la modale', async () => {
    setup()
    await screen.findByText("Items d'habilitation")
    fireEvent.keyDown(itemRow('Dosimétrie passive'), { key: 'a' })
    expect(screen.queryByRole('heading', { name: 'Dosimétrie passive' })).not.toBeInTheDocument()
  })
})

describe('HabilitationTab — item daté (formations RP)', () => {
  it('affiche la prochaine échéance calculée et vide → envoie null (non réalisée)', async () => {
    const user = setup({ habilitation: hab({ formation_rp_travailleurs_date: '2025-02-10' }) })
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Formation RP travailleurs'))

    const date = screen.getByLabelText(/Date de réalisation/)
    await waitFor(() => expect(date).toHaveValue('10/02/2025'))
    expect(screen.getByText('10/02/2028')).toBeInTheDocument() // + 3 ans

    await user.clear(date)
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))
    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('habilitation_update', expect.objectContaining({
        travailleurId: 1, formationRpTravailleursDate: null, delaiAlerteFormationRpTrav: 1,
      }))
    })
  })

  it('« Utiliser la date du jour » préremplit la date du jour', async () => {
    const user = setup()
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Formation RP patients'))
    await user.click(screen.getByRole('button', { name: 'Utiliser la date du jour' }))
    await waitFor(() => expect(screen.getByLabelText(/Date de réalisation/)).toHaveValue('01/03/2026'))
  })

  it('jour/mois inversés : message explicite, aucun envoi', async () => {
    const user = setup()
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Formation RP patients'))
    await user.type(screen.getByLabelText(/Date de réalisation/), '03252025')
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))
    expect(await screen.findByText(/Jour et mois semblent inversés — saisissez 25\/03\/2025/)).toBeInTheDocument()
    expect(callsOf('habilitation_update')).toHaveLength(0)
  })

  it('délai d\'alerte non entier : message explicite', async () => {
    const user = setup()
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Formation RP patients'))
    const delai = screen.getByLabelText(/Délai d'alerte/)
    await user.clear(delai)
    await user.type(delai, '1,5')
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))
    expect(await screen.findByText(/doit être un nombre entier de mois/)).toBeInTheDocument()
    expect(callsOf('habilitation_update')).toHaveLength(0)
  })

  it('erreur backend : message traduit dans la modale, qui reste ouverte', async () => {
    const user = setup({ overrides: { habilitation_update: () => Promise.reject('database is locked') } })
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Formation RP patients'))
    await user.type(screen.getByLabelText(/Date de réalisation/), '10/02/2025')
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))
    expect(await screen.findByText(/Impossible d'enregistrer : formation rp patients : la base de données est occupée/)).toBeInTheDocument()
    expect(screen.getByRole('heading', { name: 'Éditer Formation RP patients' })).toBeInTheDocument()
  })

  it('délai d\'alerte modifié : propose la propagation et appelle habilitation_alerte_propagate', async () => {
    const user = setup()
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Formation RP patients'))
    const delai = screen.getByLabelText(/Délai d'alerte/)
    await user.clear(delai)
    await user.type(delai, '4')
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))

    expect(await screen.findByText("Délai d'alerte modifié")).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: /Tous les travailleurs/ }))
    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('habilitation_alerte_propagate', {
        etablissementId: 1, itemType: 'formation_rp_patient', delaiMois: 4, scope: 'all',
      })
    })
  })
})

describe('HabilitationTab — visite médicale', () => {
  // A1 (retour client v1.0.2) : « plantage dès qu'on tape plus de 4 caractères ».
  // Chaque frappe produit une date partielle (15/0, 15/01/2…) : elle ne doit jamais
  // atteindre le calcul d'échéance ni faire disparaître la modale.
  const FRAPPES = ['1', '5', '0', '1', '2', '0', '2', '6']
  const ATTENDU = ['1', '15', '15/0', '15/01', '15/01/2', '15/01/20', '15/01/202', '15/01/2026']

  it.each<[string, Partial<Habilitation> | null, 'directe' | null]>([
    ['mode durée', null, null],
    ['mode date directe', null, 'directe'],
    ['visite déjà saisie (durée)', { visite_medicale_date: '2025-09-01', visite_medicale_duree_mois: 12 }, null],
    ['visite déjà saisie (péremption)', { visite_medicale_date: '2025-09-01', visite_medicale_date_peremption: '2026-09-01' }, null],
  ])('saisie caractère par caractère sans plantage — %s', async (_nom, existant, mode) => {
    const user = setup({ habilitation: hab(existant ?? {}) })
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Visite médicale'))
    if (mode === 'directe') await user.click(screen.getByLabelText(/Date de péremption directe/))
    const date = screen.getByLabelText(/^Date de visite/)
    // Préremplissage terminé avant d'effacer (CI lente : sinon il peut écraser la saisie).
    await waitFor(() => expect(date).toHaveValue(existant?.visite_medicale_date ? '01/09/2025' : ''))
    await user.clear(date)
    await waitFor(() => expect(date).toHaveValue(''))
    for (let i = 0; i < FRAPPES.length; i++) {
      await user.type(date, FRAPPES[i])
      expect(screen.getByLabelText(/^Date de visite/)).toHaveValue(ATTENDU[i])
      expect(screen.getByText('Éditer Visite médicale')).toBeInTheDocument()
      // Aucune échéance calculée sur une date partielle.
      if (i < FRAPPES.length - 1) expect(screen.queryByText(/Péremption calculée/)).not.toBeInTheDocument()
    }
    if (mode === 'directe' || existant?.visite_medicale_date_peremption) {
      expect(screen.getByLabelText(/^Date de péremption\*?$/)).toBeInTheDocument()
    } else {
      expect(screen.getByText('Péremption calculée :')).toBeInTheDocument()
      expect(screen.getByText(/15\/01\/202[67]/)).toBeInTheDocument()
    }
    expect(callsOf('habilitation_update')).toHaveLength(0)
  })

  it('mode durée : péremption calculée sans décalage (15/01/2026 + 6 mois = 15/07/2026), péremption directe effacée', async () => {
    const user = setup()
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Visite médicale'))

    await user.type(screen.getByLabelText(/^Date de visite/), '15/01/2026')
    const duree = screen.getByLabelText(/Durée de validité/)
    await user.clear(duree)
    await user.type(duree, '6')
    expect(screen.getByText('15/07/2026')).toBeInTheDocument()

    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))
    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('habilitation_update', expect.objectContaining({
        travailleurId: 1,
        visiteMedicaleDate: '2026-01-15',
        visiteMedicaleDureeMois: 6,
        visiteMedicaleDatePeremption: null,
      }))
    })
  })

  it('mode durée : date de visite obligatoire et durée hors bornes expliquées', async () => {
    const user = setup()
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Visite médicale'))
    const duree = screen.getByLabelText(/Durée de validité/)
    await user.clear(duree)
    await user.type(duree, '0')
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))

    expect(await screen.findByText(/La date de visite est obligatoire/)).toBeInTheDocument()
    expect(screen.getByText(/La durée de validité doit être comprise? entre 1 et 60 mois/)).toBeInTheDocument()
    expect(callsOf('habilitation_update')).toHaveLength(0)
  })

  it('mode durée : visite dans le futur refusée', async () => {
    const user = setup()
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Visite médicale'))
    await user.type(screen.getByLabelText(/^Date de visite/), '02/03/2026')
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))
    expect(await screen.findByText(/La date de visite ne peut pas être dans le futur/)).toBeInTheDocument()
  })

  it('mode date directe : propose visite + 12 mois, envoie la péremption et une durée nulle', async () => {
    const user = setup()
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Visite médicale'))
    await user.click(screen.getByLabelText(/Date de péremption directe/))

    await user.type(screen.getByLabelText(/^Date de visite/), '15/01/2026')
    const peremption = screen.getByLabelText(/^Date de péremption\*?$/)
    await waitFor(() => expect(peremption).toHaveValue('15/01/2027'))

    await user.clear(peremption)
    await user.type(peremption, '30/06/2026')
    expect(screen.getByText(/Date indiquée par le médecin du travail/)).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))
    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('habilitation_update', expect.objectContaining({
        visiteMedicaleDate: '2026-01-15',
        visiteMedicaleDureeMois: null,
        visiteMedicaleDatePeremption: '2026-06-30',
      }))
    })
  })

  it('ouvre directement en mode date directe si une péremption est enregistrée, et l\'affiche comme échéance', async () => {
    const user = setup({ habilitation: hab({ visite_medicale_date: '2025-09-01', visite_medicale_date_peremption: '2026-09-01' }) })
    await screen.findByText("Items d'habilitation")
    expect(itemRow('Visite médicale')).toHaveTextContent('Réalisé le 01/09/2025 · échéance le 01/09/2026')
    await user.click(itemRow('Visite médicale'))
    expect(screen.getByLabelText(/Date de péremption directe/)).toBeChecked()
    await waitFor(() => expect(screen.getByLabelText(/^Date de péremption\*?$/)).toHaveValue('01/09/2026'))
  })

  it('erreur backend traduite', async () => {
    const user = setup({ overrides: { habilitation_update: () => Promise.reject('NOT NULL constraint failed: habilitation.visite_medicale_date') } })
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Visite médicale'))
    await user.type(screen.getByLabelText(/^Date de visite/), '15/01/2026')
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))
    expect(await screen.findByText(/Impossible d'enregistrer la visite médicale : le champ « visite medicale date » est obligatoire/)).toBeInTheDocument()
  })
})

describe('HabilitationTab — évaluation des compétences (lot F)', () => {
  const item = (code: string, cotation: Evaluation['items'][number]['cotation']) =>
    ({ code, section: 'S', libelle: `Item ${code}`, ordre: 1, cotation })

  it('sans évaluation : « Non évalué » et bouton « Rédiger une évaluation »', async () => {
    setup()
    expect(await screen.findByText('Évaluation des compétences')).toBeInTheDocument()
    expect(await screen.findByText('Aucune évaluation enregistrée.', { exact: false })).toBeInTheDocument()
    expect(screen.getAllByText('Non évalué').length).toBeGreaterThan(0)
    expect(screen.getAllByRole('button', { name: /Rédiger une évaluation/ }).length).toBeGreaterThan(0)
  })

  it('dernière évaluation terminée : résultat et date en JJ/MM/AAAA, le brouillon n’est pas le résultat', async () => {
    setup({
      evaluations: [
        { id: 2, travailleur_id: 1, date_evaluation: '2026-02-20', grille: 'v1', created_at: '', brouillon: true, items: [item('a', 'A')] },
        { id: 1, travailleur_id: 1, date_evaluation: '2026-02-10', grille: 'v1', created_at: '', brouillon: false, items: [item('a', 'A'), item('b', 'E')] },
      ],
    })
    expect(await screen.findAllByText('Non habilité au poste : 1 item à acquérir')).not.toHaveLength(0)
    expect(screen.getAllByText(/10\/02\/2026/).length).toBeGreaterThan(0)
    expect(screen.getAllByText(/Brouillon/).length).toBeGreaterThan(0)
  })
})

describe('HabilitationTab — formation aux appareils (lot G)', () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['Date'] })
    vi.setSystemTime(new Date('2026-03-01T10:00:00'))
  })
  afterEach(() => { vi.useRealTimers() })

  it('appareil sans date : « À former », la saisie propose la date du jour et envoie la date ISO', async () => {
    const user = setup()
    expect(await screen.findByText('À former')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Saisir la formation : Panoramique Salle 2' }))
    const date = screen.getByLabelText(/Date de formation/)
    expect(date).toHaveValue('01/03/2026')
    await user.clear(date)
    await user.type(date, '01022026')
    await user.click(screen.getByRole('button', { name: 'Enregistrer : Panoramique Salle 2' }))
    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('formation_set', {
        travailleurIds: [1], appareilId: 5, dateFormation: '2026-02-01',
      })
    })
  })

  it('date dans le futur : message explicite, aucun envoi', async () => {
    const user = setup()
    await user.click(await screen.findByRole('button', { name: 'Saisir la formation : Panoramique Salle 2' }))
    const date = screen.getByLabelText(/Date de formation/)
    await user.clear(date)
    await user.type(date, '02032026')
    await user.click(screen.getByRole('button', { name: 'Enregistrer : Panoramique Salle 2' }))
    expect(await screen.findByText(/ne peut pas être dans le futur/)).toBeInTheDocument()
    expect(callsOf('formation_set')).toHaveLength(0)
  })

  it('date vide : obligatoire, aucun envoi', async () => {
    const user = setup()
    await user.click(await screen.findByRole('button', { name: 'Saisir la formation : Panoramique Salle 2' }))
    await user.clear(screen.getByLabelText(/Date de formation/))
    await user.click(screen.getByRole('button', { name: 'Enregistrer : Panoramique Salle 2' }))
    expect(await screen.findByText(/La date de formation est obligatoire/)).toBeInTheDocument()
    expect(callsOf('formation_set')).toHaveLength(0)
  })

  it('appareil formé : « Formé le JJ/MM/AAAA » ; « Modifier » préremplit la date enregistrée', async () => {
    const user = setup({ formations: [{ travailleur_id: 1, appareil_id: 5, date_formation: '2025-06-01' }] })
    expect(await screen.findByText('Formé le 01/06/2025')).toBeInTheDocument()
    await user.click(screen.getByRole('button', { name: 'Modifier la date de formation : Panoramique Salle 2' }))
    expect(screen.getByLabelText(/Date de formation/)).toHaveValue('01/06/2025')
  })

  it("dates de formation illisibles : message d'erreur, aucun appareil affiché « À former »", async () => {
    setup({ overrides: { formation_list_for_travailleur: async () => { throw 'Base indisponible' } } })
    expect(await screen.findByText(/Impossible de charger les dates de formation aux appareils/)).toBeInTheDocument()
    expect(screen.queryByText('À former')).not.toBeInTheDocument()
    expect(screen.queryByRole('button', { name: 'Saisir la formation : Panoramique Salle 2' })).not.toBeInTheDocument()
  })

  it('« Effacer » demande confirmation sur place puis appelle formation_delete', async () => {
    const user = setup({ formations: [{ travailleur_id: 1, appareil_id: 5, date_formation: '2025-06-01' }] })
    await user.click(await screen.findByRole('button', { name: 'Effacer la date de formation : Panoramique Salle 2' }))
    expect(screen.getByText(/L'appareil repassera « À former »/)).toBeInTheDocument()
    expect(callsOf('formation_delete')).toHaveLength(0)
    await user.click(screen.getByRole('button', { name: 'Effacer la date' }))
    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('formation_delete', { travailleurId: 1, appareilId: 5 })
    })
  })

  it('ouverture de la saisie : le focus est dans le champ date ; Échap annule et rend le focus au bouton', async () => {
    const user = setup()
    await user.click(await screen.findByRole('button', { name: 'Saisir la formation : Panoramique Salle 2' }))
    expect(screen.getByLabelText(/Date de formation/)).toHaveFocus()
    await user.keyboard('{Escape}')
    expect(screen.queryByTestId('saisie-formation')).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Saisir la formation : Panoramique Salle 2' })).toHaveFocus()
    expect(callsOf('formation_set')).toHaveLength(0)
  })

  it("confirmation d'effacement : focus sur « Annuler », Échap ferme et rend le focus ; « Retirer » désactivé pendant ce temps", async () => {
    const user = setup({ formations: [{ travailleur_id: 1, appareil_id: 5, date_formation: '2025-06-01' }] })
    await user.click(await screen.findByRole('button', { name: 'Effacer la date de formation : Panoramique Salle 2' }))
    expect(screen.getByRole('button', { name: 'Annuler' })).toHaveFocus()
    expect(screen.getByRole('button', { name: 'Retirer Panoramique Salle 2' })).toBeDisabled()
    await user.keyboard('{Escape}')
    expect(screen.queryByText(/L'appareil repassera/)).not.toBeInTheDocument()
    expect(screen.getByRole('button', { name: 'Modifier la date de formation : Panoramique Salle 2' })).toHaveFocus()
    expect(screen.getByRole('button', { name: 'Retirer Panoramique Salle 2' })).toBeEnabled()
    expect(callsOf('formation_delete')).toHaveLength(0)
  })

  it('« Effacer » puis « Annuler » : rien n\'est effacé', async () => {
    const user = setup({ formations: [{ travailleur_id: 1, appareil_id: 5, date_formation: '2025-06-01' }] })
    await user.click(await screen.findByRole('button', { name: 'Effacer la date de formation : Panoramique Salle 2' }))
    await user.click(screen.getByRole('button', { name: 'Annuler' }))
    expect(screen.queryByText(/L'appareil repassera/)).not.toBeInTheDocument()
    expect(callsOf('formation_delete')).toHaveLength(0)
  })

  it('erreur backend à l\'effacement : message traduit dans la confirmation', async () => {
    const user = setup({
      formations: [{ travailleur_id: 1, appareil_id: 5, date_formation: '2025-06-01' }],
      overrides: { formation_delete: () => Promise.reject("Impossible d'effacer la formation : cette formation n'existe plus. Rechargez la page.") },
    })
    await user.click(await screen.findByRole('button', { name: 'Effacer la date de formation : Panoramique Salle 2' }))
    await user.click(screen.getByRole('button', { name: 'Effacer la date' }))
    expect(await screen.findByText(/cette formation n'existe plus/)).toBeInTheDocument()
  })
})

describe('HabilitationTab — modale de dosimétrie', () => {
  it('dialogue nommé, sans délai d\'alerte ni échéance, préremplit la date du jour pour une nouvelle inscription', async () => {
    const user = setup()
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Dosimétrie opérationnelle'))
    const dialog = screen.getByRole('dialog', { name: 'Dosimétrie opérationnelle' })
    expect(dialog).toHaveAttribute('aria-modal', 'true')
    expect(within(dialog).queryByLabelText(/Délai d'alerte/)).toBeNull()

    expect(within(dialog).getByLabelText(/Date d'inscription/)).toHaveValue('01/03/2026')
    expect(within(dialog).queryByText(/Prochaine échéance/)).toBeNull()
  })

  it('travailleur déjà inscrit : date existante préremplie et modifiable, aucun retour à « Non inscrit »', async () => {
    const user = setup({ habilitation: hab({ dosimetrie_passive_date: '2025-03-10' }) })
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Dosimétrie passive'))
    const dialog = screen.getByRole('dialog', { name: 'Dosimétrie passive' })
    const date = within(dialog).getByLabelText(/Date d'inscription/)
    await waitFor(() => expect(date).toHaveValue('10/03/2025'))
    expect(within(dialog).queryByRole('radio')).toBeNull()
    expect(within(dialog).queryByText(/Non inscrit/)).toBeNull()

    await user.clear(date)
    await user.type(date, '20/04/2025')
    await user.click(within(dialog).getByRole('button', { name: /^Enregistrer$/ }))

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('habilitation_dosimetrie_set', expect.objectContaining({
        travailleurId: 1, typeDosimetrie: 'passive', dateInscription: '2025-04-20',
      }))
    })
  })

  it('travailleur déjà inscrit : date vidée refusée, rien n\'est envoyé', async () => {
    const user = setup({ habilitation: hab({ dosimetrie_passive_date: '2025-03-10' }) })
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Dosimétrie passive'))
    const dialog = screen.getByRole('dialog', { name: 'Dosimétrie passive' })
    const date = within(dialog).getByLabelText(/Date d'inscription/)
    await waitFor(() => expect(date).toHaveValue('10/03/2025'))

    await user.clear(date)
    await user.click(within(dialog).getByRole('button', { name: /^Enregistrer$/ }))

    expect(await within(dialog).findByText(/La date d'inscription est obligatoire/)).toBeInTheDocument()
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('habilitation_dosimetrie_set', expect.anything())
  })

  it('erreur backend traduite, modale conservée', async () => {
    const user = setup({ overrides: { habilitation_dosimetrie_set: () => Promise.reject('database is locked') } })
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Dosimétrie passive'))
    await user.click(screen.getByRole('button', { name: /^Enregistrer$/ }))
    expect(await screen.findByText(/Impossible d'enregistrer : dosimétrie passive : la base de données est occupée/)).toBeInTheDocument()
    expect(screen.getByRole('dialog', { name: 'Dosimétrie passive' })).toBeInTheDocument()
  })

  it('ancienne date enregistrée hors ISO : préremplie en JJ/MM/AAAA, enregistrable telle quelle', async () => {
    const user = setup({ habilitation: hab({ dosimetrie_passive_date: '2016-11-02 00:00:00' }) })
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Dosimétrie passive'))
    const dialog = screen.getByRole('dialog', { name: 'Dosimétrie passive' })
    await waitFor(() => expect(within(dialog).getByLabelText(/Date d'inscription/)).toHaveValue('02/11/2016'))

    await user.click(within(dialog).getByRole('button', { name: /^Enregistrer$/ }))

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('habilitation_dosimetrie_set', expect.objectContaining({ dateInscription: '2016-11-02' }))
    })
  })

  it("ancienne date illisible : champ vide (jamais la date du jour à sa place), rien n'est envoyé sans saisie", async () => {
    const user = setup({ habilitation: hab({ dosimetrie_passive_date: '2016-11-02 2e passage' }) })
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Dosimétrie passive'))
    const dialog = screen.getByRole('dialog', { name: 'Dosimétrie passive' })
    expect(within(dialog).getByLabelText(/Date d'inscription/)).toHaveValue('')

    await user.click(within(dialog).getByRole('button', { name: /^Enregistrer$/ }))

    expect(await within(dialog).findByText(/La date d'inscription est obligatoire/)).toBeInTheDocument()
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('habilitation_dosimetrie_set', expect.anything())
  })
  // Data-integrity cycle 2 : date future déjà enregistrée (ancienne saisie, import).
  it("setDosimetrie_dateFutureEnregistreeInchangee_numeroEnregistre", async () => {
    const user = setup({ habilitation: hab({ dosimetrie_passive_date: '2026-06-01' }) })
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Dosimétrie passive'))
    const dialog = screen.getByRole('dialog', { name: 'Dosimétrie passive' })
    await waitFor(() => expect(within(dialog).getByLabelText(/Date d'inscription/)).toHaveValue('01/06/2026'))

    await user.type(within(dialog).getByLabelText(/fournisseur/i), 'FOUR-3')
    await user.click(within(dialog).getByRole('button', { name: /^Enregistrer$/ }))

    await waitFor(() => {
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('habilitation_dosimetrie_set', expect.objectContaining({
        dateInscription: '2026-06-01', numero: 'FOUR-3',
      }))
    })
    expect(within(dialog).queryByText(/ne peut pas être dans le futur/)).toBeNull()
  })

  it("setDosimetrie_autreDateFuture_refuseeSansEnvoi", async () => {
    const user = setup({ habilitation: hab({ dosimetrie_passive_date: '2026-06-01' }) })
    await screen.findByText("Items d'habilitation")
    await user.click(itemRow('Dosimétrie passive'))
    const dialog = screen.getByRole('dialog', { name: 'Dosimétrie passive' })
    const date = within(dialog).getByLabelText(/Date d'inscription/)
    await waitFor(() => expect(date).toHaveValue('01/06/2026'))

    await user.clear(date)
    await user.type(date, '02/06/2026')
    await user.click(within(dialog).getByRole('button', { name: /^Enregistrer$/ }))

    expect(await within(dialog).findByText(/La date d'inscription ne peut pas être dans le futur/)).toBeInTheDocument()
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('habilitation_dosimetrie_set', expect.anything())
  })
})
