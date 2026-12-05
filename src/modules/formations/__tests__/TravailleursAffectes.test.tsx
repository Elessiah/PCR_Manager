import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import TravailleursAffectes from '../TravailleursAffectes';
import { renderWithProviders } from '../../../test/test-utils';
import type { AffectationFormation } from '../../../types/domain';

vi.mock('@tauri-apps/api/core');

// Aujourd'hui : 01/03/2026.
const travailleurs = [
  { id: 1, etablissement_id: 1, nom: 'Martin', prenom: 'Anne' },
  { id: 2, etablissement_id: 1, nom: 'Bernard', prenom: 'Luc' },
  { id: 3, etablissement_id: 1, nom: 'Petit', prenom: 'Zoé' },
];

function setup(affectations: AffectationFormation[], overrides: Record<string, () => unknown> = {}) {
  vi.mocked(invoke).mockImplementation(async (cmd: string) => {
    if (overrides[cmd]) return overrides[cmd]();
    switch (cmd) {
      case 'travailleur_list': return travailleurs;
      case 'formation_list_for_appareil': return affectations;
      default: return null;
    }
  });
  renderWithProviders(<TravailleursAffectes appareilId={7} designation="Arceau bloc" />);
  return userEvent.setup();
}

const liste = () => screen.getByRole('list', { name: 'Travailleurs affectés à Arceau bloc' });
const saisieGroupee = () => screen.getByTestId('saisie-groupee-formation');
const caseDe = (nom: string) => within(saisieGroupee()).getByRole('checkbox', { name: new RegExp(nom) });

describe('TravailleursAffectes', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-03-01T10:00:00'));
  });
  afterEach(() => { vi.useRealTimers(); });

  it('liste_affectes_formeLeOuAFormer', async () => {
    setup([{ travailleur_id: 1, date_formation: '2025-11-02', affecte: true }, { travailleur_id: 2, date_formation: null, affecte: true }]);

    await screen.findByRole('list', { name: 'Travailleurs affectés à Arceau bloc' });
    const lignes = within(liste()).getAllByRole('listitem');
    expect(lignes).toHaveLength(2);
    expect(lignes[0]).toHaveTextContent('Luc Bernard');
    expect(lignes[0]).toHaveTextContent('À former');
    expect(lignes[1]).toHaveTextContent('Anne Martin');
    expect(lignes[1]).toHaveTextContent('Formé le 02/11/2025');
    expect(liste()).not.toHaveTextContent('Zoé Petit');
  });

  it('liste_aucunAffecte_messageVide', async () => {
    setup([]);

    expect(await screen.findByText(/Aucun travailleur affecté à cet appareil/)).toBeInTheDocument();
  });

  it('saisieGroupee_cocherAFormer_cocheSeulementLesAFormer', async () => {
    const user = setup([{ travailleur_id: 1, date_formation: '2025-11-02', affecte: true }, { travailleur_id: 2, date_formation: null, affecte: true }]);
    await user.click(await screen.findByRole('button', { name: /Saisir une formation/ }));

    await user.click(screen.getByRole('button', { name: 'Cocher les travailleurs à former (1)' }));

    expect(caseDe('Luc Bernard')).toBeChecked();
    expect(caseDe('Anne Martin')).not.toBeChecked();
    expect(caseDe('Zoé Petit')).not.toBeChecked();
  });

  it('saisieGroupee_aucunCoche_messageSansEnvoi', async () => {
    const user = setup([{ travailleur_id: 2, date_formation: null, affecte: true }]);
    await user.click(await screen.findByRole('button', { name: /Saisir une formation/ }));

    await user.click(screen.getByRole('button', { name: 'Enregistrer : Arceau bloc' }));

    expect(await screen.findByText('Cochez au moins un travailleur formé.')).toBeInTheDocument();
    expect(vi.mocked(invoke)).not.toHaveBeenCalledWith('formation_set', expect.anything());
  });

  it('saisieGroupee_travailleursCoches_envoieFormationSetAvecIdsEtDate', async () => {
    const user = setup([{ travailleur_id: 2, date_formation: null, affecte: true }]);
    await user.click(await screen.findByRole('button', { name: /Saisir une formation/ }));
    await user.click(caseDe('Luc Bernard'));
    await user.click(caseDe('Zoé Petit'));
    const date = screen.getByLabelText(/Date de formation/);
    await user.clear(date);
    await user.type(date, '15022026');

    await user.click(screen.getByRole('button', { name: 'Enregistrer (2 travailleurs) : Arceau bloc' }));

    await waitFor(() => expect(vi.mocked(invoke)).toHaveBeenCalledWith('formation_set', {
      travailleurIds: [2, 3], appareilId: 7, dateFormation: '2026-02-15',
    }));
  });

  it('saisieGroupee_nonAffecte_statutNonAffecte', async () => {
    const user = setup([{ travailleur_id: 2, date_formation: null, affecte: true }]);
    await user.click(await screen.findByRole('button', { name: /Saisir une formation/ }));

    expect(caseDe('Zoé Petit').closest('label')).toHaveTextContent('Non affecté');
  });

  it('saisieGroupee_formeNonAffecte_dateGardeeAffichee', async () => {
    const user = setup([{ travailleur_id: 2, date_formation: null, affecte: true }, { travailleur_id: 3, date_formation: '2025-10-05', affecte: false }]);
    await user.click(await screen.findByRole('button', { name: /Saisir une formation/ }));

    expect(liste()).not.toHaveTextContent('Zoé Petit');
    expect(caseDe('Zoé Petit').closest('label')).toHaveTextContent('Formé le 05/10/2025, non affecté');
  });

  it('chargementEnErreur_messageEtSaisieMasquee', async () => {
    setup([], { formation_list_for_appareil: () => { throw 'Base indisponible'; } });

    expect(await screen.findByRole('alert')).toHaveTextContent(/Impossible de charger les travailleurs affectés/);
    expect(screen.queryByRole('button', { name: /Saisir une formation/ })).not.toBeInTheDocument();
  });

  it('saisieGroupee_erreurBackend_messageAffiche', async () => {
    const user = setup([{ travailleur_id: 2, date_formation: null, affecte: true }], {
      formation_set: () => { throw "Impossible d'enregistrer la formation : l'appareil n'existe plus. Rechargez la page."; },
    });
    await user.click(await screen.findByRole('button', { name: /Saisir une formation/ }));
    await user.click(caseDe('Luc Bernard'));

    await user.click(screen.getByRole('button', { name: 'Enregistrer : Arceau bloc' }));

    expect(await screen.findByText(/l'appareil n'existe plus/)).toBeInTheDocument();
  });

  it('saisieGroupee_ouverture_focusPremiereCaseEtGroupeNomme', async () => {
    const user = setup([{ travailleur_id: 2, date_formation: null, affecte: true }]);
    await user.click(await screen.findByRole('button', { name: /Saisir une formation/ }));

    expect(screen.getAllByRole('group', { name: 'Formation à Arceau bloc' })).toHaveLength(2);
    expect(caseDe('Bernard')).toHaveFocus();
  });

  it('saisieGroupee_echap_fermeEtRendLeFocusAuBouton', async () => {
    const user = setup([{ travailleur_id: 2, date_formation: null, affecte: true }]);
    await user.click(await screen.findByRole('button', { name: /Saisir une formation/ }));

    await user.keyboard('{Escape}');

    expect(screen.queryByTestId('saisie-groupee-formation')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: /Saisir une formation/ })).toHaveFocus();
  });

  it('saisieGroupee_annuler_rendLeFocusAuBouton', async () => {
    const user = setup([{ travailleur_id: 2, date_formation: null, affecte: true }]);
    await user.click(await screen.findByRole('button', { name: /Saisir une formation/ }));

    await user.click(screen.getByRole('button', { name: 'Annuler' }));

    expect(screen.getByRole('button', { name: /Saisir une formation/ })).toHaveFocus();
  });

  it('travailleursEnErreur_afficheErreurSansDireAucunAffecte', async () => {
    setup([{ travailleur_id: 2, date_formation: null, affecte: true }], {
      travailleur_list: () => { throw new Error('liste indisponible'); },
    });

    expect(await screen.findByRole('alert')).toBeInTheDocument();
    expect(screen.queryByText(/Aucun travailleur affecté à cet appareil/)).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Saisir une formation/ })).not.toBeInTheDocument();
  });
});
