import { describe, it, expect, vi, beforeEach } from 'vitest'
import { renderWithProviders, screen, waitFor, within } from '../../../test/test-utils'
import { invoke } from '@tauri-apps/api/core'
import userEvent from '@testing-library/user-event'
import TravailleursList from '../TravailleursList'
import ImportExcelModal, { travailleursLabel } from '../ImportExcelModal'
import type { ApercuImportTravailleurs } from '../../../types/domain'

vi.mock('@tauri-apps/api/core')

// Lot V : import de travailleurs depuis Excel (identités fictives).
const APERCU: ApercuImportTravailleurs = {
  jeton: 'jeton-1',
  etablissement_id: 1,
  a_importer: 2,
  deja_presents: 1,
  erreurs: 1,
  lignes: [
    { ligne: 3, nom: 'Bernard', prenom: 'Camille', statut: 'a_importer', erreurs: [], avertissements: [], doublon: null },
    {
      ligne: 4, nom: 'Roux', prenom: 'Inès', statut: 'a_importer', erreurs: [],
      avertissements: [{ colonne: 'FONCTION', message: 'fonction non reconnue : laissée vide.' }], doublon: null,
    },
    { ligne: 5, nom: 'BERNARD', prenom: 'camille', statut: 'deja_present', erreurs: [], avertissements: [], doublon: 'en double dans le fichier (ligne 3).' },
    {
      ligne: 6, nom: 'Garnier', prenom: '', statut: 'erreur',
      erreurs: [{ colonne: 'PRENOM', message: 'le prénom est obligatoire.' }], avertissements: [], doublon: null,
    },
  ],
}

let reponses: Record<string, (args?: unknown) => unknown>

beforeEach(() => {
  reponses = {
    travailleur_list: () => [],
    travailleur_import_excel_analyser: () => APERCU,
    travailleur_import_excel_appliquer: () => 2,
    travailleur_import_excel_abandonner: () => undefined,
    travailleur_import_excel_modele: () => true,
  }
  vi.mocked(invoke).mockReset()
  vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
    const r = reponses[cmd]
    return r ? r(args) : null
  })
})

const appels = (cmd: string) => vi.mocked(invoke).mock.calls.filter(c => c[0] === cmd)

describe('Liste des travailleurs : import depuis Excel', () => {
  it('analyse le fichier pour l\'établissement actif et affiche l\'aperçu', async () => {
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })
    await userEvent.click(screen.getByRole('button', { name: /Importer depuis Excel/i }))
    const dialog = await screen.findByRole('dialog', { name: /aperçu/i })
    expect(appels('travailleur_import_excel_analyser')[0][1]).toEqual({ etablissementId: 1 })
    expect(within(screen.getByTestId('import-excel-compte-a-importer')).getByText('2')).toBeInTheDocument()
    expect(within(screen.getByTestId('import-excel-compte-deja-presents')).getByText('1')).toBeInTheDocument()
    expect(within(screen.getByTestId('import-excel-compte-erreurs')).getByText('1')).toBeInTheDocument()
    const erreur = within(dialog).getByTestId('import-excel-ligne-6')
    expect(within(erreur).getByText('Erreur')).toBeInTheDocument()
    expect(within(erreur).getByText(/Erreur · PRENOM/)).toBeInTheDocument()
    expect(within(dialog).getByText(/en double dans le fichier/)).toBeInTheDocument()
    expect(within(dialog).getByRole('button', { name: 'Importer 2 travailleurs' })).toBeEnabled()
    // Rien n'est écrit tant que l'utilisateur n'a pas confirmé.
    expect(appels('travailleur_import_excel_appliquer')).toHaveLength(0)
  })

  it('dialogue annulé : aucun aperçu, aucune erreur', async () => {
    reponses.travailleur_import_excel_analyser = () => null
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })
    await userEvent.click(screen.getByRole('button', { name: /Importer depuis Excel/i }))
    await waitFor(() => expect(appels('travailleur_import_excel_analyser')).toHaveLength(1))
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(screen.queryByRole('alert')).toBeNull()
  })

  it('fichier refusé : le message de l\'application est affiché sur la page', async () => {
    reponses.travailleur_import_excel_analyser = () => {
      throw 'Ce fichier ne suit pas le modèle d\'import : colonne inattendue « Adresse ».'
    }
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })
    await userEvent.click(screen.getByRole('button', { name: /Importer depuis Excel/i }))
    expect(await screen.findByRole('alert')).toHaveTextContent('colonne inattendue « Adresse »')
    expect(screen.queryByRole('dialog')).toBeNull()
  })

  it('importe après confirmation, puis affiche le rapport', async () => {
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })
    await userEvent.click(screen.getByRole('button', { name: /Importer depuis Excel/i }))
    await userEvent.click(await screen.findByRole('button', { name: 'Importer 2 travailleurs' }))
    expect(await screen.findByTestId('import-excel-rapport')).toHaveTextContent('2 travailleurs ajoutés')
    expect(appels('travailleur_import_excel_appliquer')[0][1]).toEqual({ jeton: 'jeton-1', etablissementId: 1, attendus: 2 })
    // La liste est relue.
    await waitFor(() => expect(appels('travailleur_list').length).toBeGreaterThan(1))
    await userEvent.click(screen.getByRole('button', { name: 'Fermer' }))
    expect(screen.queryByRole('dialog')).toBeNull()
    // Après un import réussi, rien à abandonner.
    expect(appels('travailleur_import_excel_abandonner')).toHaveLength(0)
  })

  it('Annuler abandonne l\'analyse sans rien écrire', async () => {
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })
    await userEvent.click(screen.getByRole('button', { name: /Importer depuis Excel/i }))
    await userEvent.click(await screen.findByRole('button', { name: 'Annuler' }))
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(appels('travailleur_import_excel_abandonner')).toHaveLength(1)
    expect(appels('travailleur_import_excel_appliquer')).toHaveLength(0)
  })

  it('Échap ferme l\'aperçu et abandonne l\'analyse', async () => {
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })
    await userEvent.click(screen.getByRole('button', { name: /Importer depuis Excel/i }))
    await screen.findByRole('dialog')
    await userEvent.keyboard('{Escape}')
    expect(screen.queryByRole('dialog')).toBeNull()
    expect(appels('travailleur_import_excel_abandonner')).toHaveLength(1)
  })

  // Revue de code : Échap pendant l'écriture ne ferme pas la fenêtre et n'abandonne pas l'analyse.
  it('Échap pendant l\'import ne ferme rien, puis le compte rendu s\'affiche', async () => {
    let terminer: (n: number) => void = () => undefined
    reponses.travailleur_import_excel_appliquer = () => new Promise<number>(r => { terminer = r })
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })
    await userEvent.click(screen.getByRole('button', { name: /Importer depuis Excel/i }))
    await userEvent.click(await screen.findByRole('button', { name: 'Importer 2 travailleurs' }))
    await screen.findByRole('button', { name: 'Import en cours…' })
    await userEvent.keyboard('{Escape}')
    expect(screen.getByRole('dialog')).toBeInTheDocument()
    expect(appels('travailleur_import_excel_abandonner')).toHaveLength(0)
    terminer(2)
    expect(await screen.findByTestId('import-excel-rapport')).toHaveTextContent('2 travailleurs ajoutés')
  })

  it('import refusé par l\'application : message affiché, bouton désactivé', async () => {
    reponses.travailleur_import_excel_appliquer = () => {
      throw 'Import interrompu, aucun travailleur n\'a été ajouté : l\'établissement actif a changé.'
    }
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })
    await userEvent.click(screen.getByRole('button', { name: /Importer depuis Excel/i }))
    const bouton = await screen.findByRole('button', { name: 'Importer 2 travailleurs' })
    await userEvent.click(bouton)
    expect(await screen.findByRole('alert')).toHaveTextContent('aucun travailleur n\'a été ajouté')
    expect(bouton).toBeDisabled()
    await userEvent.click(screen.getByRole('button', { name: 'Fermer' }))
    // L'analyse est déjà consommée par le refus : pas d'abandon à envoyer.
    expect(appels('travailleur_import_excel_abandonner')).toHaveLength(0)
  })

  it('Télécharger le modèle appelle la commande d\'enregistrement', async () => {
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })
    await userEvent.click(screen.getByRole('button', { name: /Télécharger le modèle/i }))
    await waitFor(() => expect(appels('travailleur_import_excel_modele')).toHaveLength(1))
  })

  it('modèle non enregistré : l\'erreur est affichée', async () => {
    reponses.travailleur_import_excel_modele = () => { throw 'Impossible d\'enregistrer le modèle : dossier protégé.' }
    renderWithProviders(<TravailleursList />, { route: '/travailleurs' })
    await userEvent.click(screen.getByRole('button', { name: /Télécharger le modèle/i }))
    expect(await screen.findByRole('alert')).toHaveTextContent('dossier protégé')
  })
})

describe('Aperçu d\'import : cas limites', () => {
  it('aucune ligne à importer : bouton désactivé', () => {
    const apercu = { ...APERCU, a_importer: 0, lignes: APERCU.lignes.filter(l => l.statut !== 'a_importer') }
    renderWithProviders(<ImportExcelModal apercu={apercu} onClose={() => undefined} />)
    expect(screen.getByRole('button', { name: 'Importer 0 travailleur' })).toBeDisabled()
  })

  it('établissement actif différent de celui de l\'analyse : import impossible', () => {
    renderWithProviders(<ImportExcelModal apercu={{ ...APERCU, etablissement_id: 99 }} onClose={() => undefined} />)
    expect(screen.getByRole('button', { name: 'Importer 2 travailleurs' })).toBeDisabled()
    expect(screen.getByRole('alert')).toHaveTextContent('L\'établissement actif a changé')
  })

  it('fichier vide : message clair, bouton désactivé', () => {
    const apercu = { ...APERCU, a_importer: 0, deja_presents: 0, erreurs: 0, lignes: [] }
    renderWithProviders(<ImportExcelModal apercu={apercu} onClose={() => undefined} />)
    expect(screen.getByTestId('import-excel-vide')).toHaveTextContent('Aucune ligne de travailleur')
    expect(screen.getByRole('button', { name: 'Importer 0 travailleur' })).toBeDisabled()
  })

  it('erreur et avertissement se distinguent par un mot, pas seulement par la couleur', () => {
    renderWithProviders(<ImportExcelModal apercu={APERCU} onClose={() => undefined} />)
    expect(within(screen.getByTestId('import-excel-ligne-4')).getByText(/Avertissement · FONCTION/)).toBeInTheDocument()
    expect(within(screen.getByTestId('import-excel-ligne-6')).getByText(/Erreur · PRENOM/)).toBeInTheDocument()
  })

  it('le focus entre dans la fenêtre à l\'ouverture', () => {
    renderWithProviders(<ImportExcelModal apercu={APERCU} onClose={() => undefined} />)
    expect(screen.getByRole('dialog')).toHaveFocus()
  })

  it('zone de lignes défilante accessible au clavier, intro rattachée au dialogue', () => {
    renderWithProviders(<ImportExcelModal apercu={APERCU} onClose={() => undefined} />)
    const region = screen.getByRole('region', { name: 'Lignes du fichier' })
    expect(region).toHaveAttribute('tabindex', '0')
    expect(screen.getByRole('dialog')).toHaveAccessibleDescription(/Rien n'est encore enregistré/)
  })

  it('libellés au singulier et au pluriel', () => {
    expect(travailleursLabel(1)).toBe('1 travailleur')
    expect(travailleursLabel(3)).toBe('3 travailleurs')
  })
})
