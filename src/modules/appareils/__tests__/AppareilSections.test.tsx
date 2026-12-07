import { describe, it, expect, vi, beforeEach } from 'vitest';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { act } from 'react';
import { Link, useLocation, useNavigationType } from 'react-router';
import { toast } from 'sonner';
import { useQueryClient, type QueryClient } from '@tanstack/react-query';
import { renderWithProviders, screen, waitFor, within } from '../../../test/test-utils';
import AppareilFiche from '../AppareilFiche';
import type { Appareil, Travailleur } from '../../../types/domain';

vi.mock('@tauri-apps/api/core');
vi.mock('sonner', () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

// Lot O2 : fiche appareil modifiable en place, section par section (comme l'établissement, lot O).
const app: Appareil = {
  id: 1,
  etablissement_id: 1,
  designation: 'Arceau bloc 2',
  marque: 'Philips',
  modele: 'Zenition',
  numero_serie: 'SN-1',
  type_: 'Fixe',
  annee_mise_en_service: 2019,
  date_mise_en_service: '2019-03-15',
  lieu_utilisation: 'Bloc 2',
  utilisation_partagee: 0,
  tension_nominale_kv: 120.5,
  intensite_maximale_ma: 300,
  created_at: '2023-01-01T00:00:00Z',
  updated_at: '2023-01-01T00:00:00Z',
};

/** Charge utile d'`appareil_update` quand rien n'est modifié : celle de l'ancienne fenêtre « Modifier ». */
const PAYLOAD_INCHANGE = {
  id: 1,
  etablissementId: 1,
  designation: 'Arceau bloc 2',
  marque: 'Philips',
  modele: 'Zenition',
  numeroSerie: 'SN-1',
  type: 'Fixe',
  dateMiseEnService: '2019-03-15',
  lieuUtilisation: 'Bloc 2',
  utilisationPartagee: 0,
  tensionNominaleKv: 120.5,
  intensiteMaximaleMa: 300,
};

const autre: Appareil = { ...app, id: 2, designation: 'Panoramique', numero_serie: 'SN-2' };
const travailleur = { id: 7, etablissement_id: 1, nom: 'Durand', prenom: 'Léa' } as Travailleur;

const calls = (cmd: string) => vi.mocked(invoke).mock.calls.filter(([c]) => c === cmd);
const modifier = (titre: string) => screen.getByRole('button', { name: `Modifier — ${titre}` });

function mock(fiche: (id: number) => Appareil = () => app, extra: Record<string, (a: unknown) => unknown> = {}) {
  vi.mocked(invoke).mockImplementation(async (cmd: string, a?: unknown) => {
    if (extra[cmd]) return extra[cmd](a);
    switch (cmd) {
      case 'appareil_get': return fiche((a as { id: number }).id);
      case 'appareil_list': return [app, autre];
      case 'travailleur_list': return [travailleur];
      case 'formation_list_for_appareil': return [{ travailleur_id: 7, appareil_id: 1, date_formation: null, affecte: true }];
      default: return [];
    }
  });
}

beforeEach(() => {
  vi.clearAllMocks();
  mock();
});

function Emplacement() {
  const l = useLocation();
  const type = useNavigationType();
  return <><div data-testid="emplacement">{`${l.pathname}${l.search}`}</div><div data-testid="type-navigation">{type}</div></>;
}

async function rendre(route = '/appareils/1') {
  const user = userEvent.setup();
  renderWithProviders(<><AppareilFiche /><Emplacement /><Link to="/appareils/2">Autre fiche</Link></>, { route, path: '/appareils/:id' });
  await screen.findByRole('heading', { name: 'Arceau bloc 2' });
  return user;
}

describe('AppareilFiche — édition section par section', () => {
  it('AppareilFiche_noGlobalModifier_eachSectionHasItsOwn', async () => {
    await rendre();
    expect(modifier('Informations générales')).toBeInTheDocument();
    expect(modifier('Caractéristiques techniques')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Modifier' })).not.toBeInTheDocument();
    // La désignation (titre de la page) se lit et se modifie dans « Informations générales ».
    expect(within(screen.getByRole('region', { name: 'Informations générales' })).getByText('Arceau bloc 2')).toBeInTheDocument();
  });

  it.each([
    ['Informations générales', 'app-designation'],
    ['Caractéristiques techniques', 'app-tensionNominaleKv'],
  ])('AppareilFiche_saveUnchanged_%s_payloadIdenticalToOldWindow', async (titre, premier) => {
    const user = await rendre();
    await user.click(modifier(titre));
    await waitFor(() => expect(document.activeElement).toBe(document.getElementById(premier)));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(calls('appareil_update')).toHaveLength(1));
    expect(calls('appareil_update')[0][1]).toEqual(PAYLOAD_INCHANGE);
    await waitFor(() => expect(document.activeElement).toBe(modifier(titre)));
  });

  it('AppareilFiche_saveGenerales_onlyItsFieldsChange', async () => {
    const user = await rendre();
    await user.click(modifier('Informations générales'));
    const lieu = screen.getByLabelText("Lieu d'utilisation");
    await user.clear(lieu);
    await user.type(lieu, '  Salle 3  ');
    await user.click(screen.getByRole('button', { name: /Utilisation partagée/ }));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(calls('appareil_update')).toHaveLength(1));
    expect(calls('appareil_update')[0][1]).toEqual({ ...PAYLOAD_INCHANGE, lieuUtilisation: 'Salle 3', utilisationPartagee: 1 });
  });

  it('AppareilFiche_saveCaracteristiques_onlyItsFieldsChange', async () => {
    const user = await rendre();
    await user.click(modifier('Caractéristiques techniques'));
    const ma = screen.getByLabelText(/Intensité maximale/);
    await user.clear(ma);
    await user.type(ma, '12,5{Enter}');
    await waitFor(() => expect(calls('appareil_update')).toHaveLength(1));
    expect(calls('appareil_update')[0][1]).toEqual({ ...PAYLOAD_INCHANGE, intensiteMaximaleMa: 12.5 });
  });

  it('AppareilFiche_invalidSavedValueElsewhere_correctedInOpenSection', async () => {
    // Tension enregistrée hors bornes (donnée ancienne ou importée) : proposée à la correction.
    mock(() => ({ ...app, tension_nominale_kv: 5000 }));
    const user = await rendre();
    await user.click(modifier('Informations générales'));
    const gen = screen.getByRole('region', { name: 'Informations générales' });
    const kv = within(gen).getByLabelText('Tension nominale (kV) (section « Caractéristiques techniques »)');
    expect(kv).toHaveValue('5000');
    await user.click(within(gen).getByRole('button', { name: /Enregistrer/ }));
    expect(await within(gen).findByText(/Certains champs sont à corriger/)).toBeInTheDocument();
    expect(document.activeElement).toBe(kv);
    expect(calls('appareil_update')).toHaveLength(0);
    await user.clear(kv);
    await user.type(kv, '120,5');
    await user.click(within(gen).getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(calls('appareil_update')).toHaveLength(1));
    expect(calls('appareil_update')[0][1]).toEqual(PAYLOAD_INCHANGE);
  });

  it('AppareilFiche_duplicateSerialStoredElsewhere_correctedInCaracteristiques', async () => {
    // N° de série enregistré en double (donnée ancienne) : le backend refuserait toute section.
    mock(() => ({ ...app, numero_serie: 'SN-2' }));
    const user = await rendre();
    await user.click(modifier('Caractéristiques techniques'));
    const carac = screen.getByRole('region', { name: 'Caractéristiques techniques' });
    const ns = await within(carac).findByLabelText('Numéro de série (section « Informations générales »)');
    await user.clear(ns);
    await user.type(ns, 'SN-1{Enter}');
    await waitFor(() => expect(calls('appareil_update')).toHaveLength(1));
    expect(calls('appareil_update')[0][1]).toEqual(PAYLOAD_INCHANGE);
  });

  it('AppareilFiche_invalidSavedValueInOwnSection_noCorrectionBlock', async () => {
    mock(() => ({ ...app, tension_nominale_kv: 5000 }));
    const user = await rendre();
    await user.click(modifier('Caractéristiques techniques'));
    expect(screen.queryByText(/Valeurs enregistrées à corriger/)).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    expect(await screen.findByText(/Saisissez la tension en kV/)).toBeInTheDocument();
    expect(calls('appareil_update')).toHaveLength(0);
  });

  it('AppareilFiche_abandonedInputOfOtherSection_neverSent', async () => {
    const user = await rendre();
    await user.click(modifier('Caractéristiques techniques'));
    const kv = screen.getByLabelText(/Tension nominale/);
    await user.clear(kv);
    await user.type(kv, '90');
    await user.click(modifier('Informations générales'));
    expect(within(screen.getByRole('region', { name: 'Caractéristiques techniques' })).getByRole('alert'))
      .toHaveTextContent('Les modifications de « Caractéristiques techniques » ne sont pas enregistrées.');
    await user.click(screen.getByRole('button', { name: 'Abandonner et modifier « Informations générales »' }));
    expect(screen.getByText('120.5 kV')).toBeInTheDocument();
    const marque = screen.getByLabelText('Marque');
    await user.clear(marque);
    await user.type(marque, 'GE{Enter}');
    await waitFor(() => expect(calls('appareil_update')).toHaveLength(1));
    expect(calls('appareil_update')[0][1]).toEqual({ ...PAYLOAD_INCHANGE, marque: 'GE' });
  });

  it('AppareilFiche_savePending_otherModifierDisabled', async () => {
    let finir: () => void = () => {};
    mock(undefined, { appareil_update: () => new Promise<void>(r => { finir = r; }) });
    const user = await rendre();
    await user.click(modifier('Caractéristiques techniques'));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(screen.getByRole('button', { name: /Enregistrement…/ })).toBeDisabled());
    expect(modifier('Informations générales')).toBeDisabled();
    await act(async () => { finir(); });
    await waitFor(() => expect(modifier('Informations générales')).toBeEnabled());
  });

  it('AppareilFiche_dirtySection_guardBeforeTabSwitch', async () => {
    const user = await rendre();
    await user.click(modifier('Informations générales'));
    await user.type(screen.getByLabelText('Marque'), 'X');
    await user.click(screen.getByRole('tab', { name: /Contrôles/ }));
    expect(screen.getByTestId('emplacement')).toHaveTextContent(/^\/appareils\/1$/);
    await user.click(screen.getByRole('button', { name: "Abandonner et ouvrir l'onglet « Contrôles »" }));
    await waitFor(() => expect(screen.getByTestId('emplacement')).toHaveTextContent('/appareils/1?onglet=controles'));
    await user.click(screen.getByRole('tab', { name: /Informations/ }));
    expect(await screen.findByText('Philips')).toBeInTheDocument();
    expect(modifier('Informations générales')).toBeEnabled();
    expect(calls('appareil_update')).toHaveLength(0);
  });

  it('AppareilFiche_cleanSection_tabSwitchClosesIt', async () => {
    const user = await rendre();
    await user.click(modifier('Caractéristiques techniques'));
    await user.click(screen.getByRole('tab', { name: /Maintenances/ }));
    await waitFor(() => expect(screen.getByTestId('emplacement')).toHaveTextContent('/appareils/1?onglet=maintenances'));
    await user.click(screen.getByRole('tab', { name: /Informations/ }));
    expect(await screen.findByRole('button', { name: 'Modifier — Caractéristiques techniques' })).toBeInTheDocument();
    expect(screen.queryByLabelText(/Tension nominale/)).not.toBeInTheDocument();
  });

  it('AppareilFiche_dirtySection_guardBeforeHistoriqueTab', async () => {
    // Lot R : le nouvel onglet « Historique » passe par le même garde (lot O2).
    const user = await rendre();
    await user.click(modifier('Informations générales'));
    await user.type(screen.getByLabelText('Marque'), 'X');
    await user.click(screen.getByRole('tab', { name: /Historique/ }));
    expect(screen.getByTestId('emplacement')).toHaveTextContent(/^\/appareils\/1$/);
    await user.click(screen.getByRole('button', { name: "Abandonner et ouvrir l'onglet « Historique »" }));
    await waitFor(() => expect(screen.getByTestId('emplacement')).toHaveTextContent('/appareils/1?onglet=historique'));
    expect(calls('appareil_update')).toHaveLength(0);
  });

  it('AppareilFiche_dirtySection_guardBeforeBackAndAssignedWorkerLink', async () => {
    const user = await rendre();
    await user.click(modifier('Informations générales'));
    await user.type(screen.getByLabelText('Marque'), 'X');
    await user.click(screen.getByRole('button', { name: /^Appareils$/ }));
    expect(screen.getByTestId('emplacement')).toHaveTextContent(/^\/appareils\/1$/);
    await user.click(screen.getByRole('button', { name: 'Continuer la saisie' }));
    await user.click(await screen.findByRole('button', { name: 'Léa Durand' }));
    expect(screen.getByTestId('emplacement')).toHaveTextContent(/^\/appareils\/1$/);
    expect(within(screen.getByRole('region', { name: 'Informations générales' })).getByRole('alert')).toBeInTheDocument();
    expect(screen.getByLabelText('Marque')).toHaveValue('PhilipsX');
  });

  it('AppareilFiche_otherDeviceOpened_sectionNeverCarriedOver', async () => {
    mock(id => (id === 2 ? autre : app));
    const user = await rendre();
    await user.click(modifier('Informations générales'));
    await user.click(screen.getByRole('link', { name: 'Autre fiche' }));
    await screen.findByRole('heading', { name: 'Panoramique' });
    expect(screen.queryByLabelText('Marque')).not.toBeInTheDocument();
    await user.click(modifier('Informations générales'));
    expect(screen.getByLabelText(/Désignation/)).toHaveValue('Panoramique');
  });

  it('AppareilFiche_backendError_shownInSectionAndInputKept', async () => {
    mock(undefined, { appareil_update: () => Promise.reject('database is locked') });
    const user = await rendre();
    await user.click(modifier('Caractéristiques techniques'));
    const kv = screen.getByLabelText(/Tension nominale/);
    await user.clear(kv);
    await user.type(kv, '90{Enter}');
    const carac = screen.getByRole('region', { name: 'Caractéristiques techniques' });
    expect(await within(carac).findByText(/Impossible d'enregistrer les modifications/)).toBeInTheDocument();
    expect(kv).toHaveValue('90');
  });

  it('AppareilFiche_reloadFailedAfterSave_nextSaveNeverSendsStaleValues', async () => {
    let getEchoue = false;
    mock(() => {
      if (getEchoue) throw 'database is locked';
      return app;
    }, { appareil_update: () => { getEchoue = true; return null; } });
    const user = await rendre();
    await user.click(modifier('Caractéristiques techniques'));
    const kv = screen.getByLabelText(/Tension nominale/);
    await user.clear(kv);
    await user.type(kv, '90{Enter}');
    await waitFor(() => expect(calls('appareil_update')).toHaveLength(1));
    await waitFor(() => expect(modifier('Informations générales')).toBeEnabled());
    await user.click(modifier('Informations générales'));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    const gen = screen.getByRole('region', { name: 'Informations générales' });
    expect(await within(gen).findByText(/n'ont pas pu être rechargées/)).toBeInTheDocument();
    expect(calls('appareil_update')).toHaveLength(1);
  });

  it('AppareilFiche_invalidatedReloadFailed_saveNeverSendsStaleValues', async () => {
    let getEchoue = false;
    let qc: QueryClient | null = null;
    function Sonde() { qc = useQueryClient(); return null; }
    mock(() => {
      if (getEchoue) throw 'database is locked';
      return app;
    });
    const user = userEvent.setup();
    renderWithProviders(<><Sonde /><AppareilFiche /></>, { route: '/appareils/1', path: '/appareils/:id' });
    await screen.findByRole('heading', { name: 'Arceau bloc 2' });
    getEchoue = true;
    await act(async () => { await qc!.invalidateQueries({ queryKey: ['appareil'] }); });
    await user.click(modifier('Caractéristiques techniques'));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    const carac = screen.getByRole('region', { name: 'Caractéristiques techniques' });
    expect(await within(carac).findByText(/n'ont pas pu être rechargées/)).toBeInTheDocument();
    expect(calls('appareil_update')).toHaveLength(0);
  });

  it('AppareilFiche_escape_cancelsAndKeepsSavedValue', async () => {
    const user = await rendre();
    await user.click(modifier('Informations générales'));
    const designation = screen.getByLabelText(/Désignation/);
    await user.clear(designation);
    await user.type(designation, 'Autre{Escape}');
    expect(screen.queryByLabelText(/Désignation/)).not.toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Arceau bloc 2' })).toBeInTheDocument();
    expect(calls('appareil_update')).toHaveLength(0);
  });

  it.each([
    ['Caractéristiques techniques'],
    ['Informations générales'],
  ])('AppareilFiche_legacyTypeOutsideList_keptWhenSaving_%s', async titre => {
    // Type enregistré hors de la liste (ancienne valeur « Volant ») : jamais effacé par une
    // section qui ne le modifie pas (revue de code, lot O2).
    mock(() => ({ ...app, type_: 'Volant' }));
    const user = await rendre();
    await user.click(modifier(titre));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(calls('appareil_update')).toHaveLength(1));
    expect(calls('appareil_update')[0][1]).toEqual({ ...PAYLOAD_INCHANGE, type: 'Volant' });
  });

  it('AppareilFiche_legacyTypeOutsideList_replacedWhenATypeIsChosen', async () => {
    mock(() => ({ ...app, type_: 'Volant' }));
    const user = await rendre();
    await user.click(modifier('Informations générales'));
    expect(screen.getByLabelText("Type d'installation")).toHaveValue('');
    await user.selectOptions(screen.getByLabelText("Type d'installation"), 'Deplacable');
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(calls('appareil_update')).toHaveLength(1));
    expect(calls('appareil_update')[0][1]).toEqual({ ...PAYLOAD_INCHANGE, type: 'Deplacable' });
  });

  it('AppareilFiche_reloadFailsRightAfterSave_userToldSavedButNotReloaded', async () => {
    let getEchoue = false;
    mock(() => {
      if (getEchoue) throw 'database is locked';
      return app;
    }, { appareil_update: () => { getEchoue = true; return null; } });
    const user = await rendre();
    await user.click(modifier('Caractéristiques techniques'));
    const kv = screen.getByLabelText(/Tension nominale/);
    await user.clear(kv);
    await user.type(kv, '90{Enter}');
    await waitFor(() => expect(toast.error).toHaveBeenCalledWith(expect.stringMatching(/^Modifications enregistrées, mais la fiche n'a pas pu être rechargée/)), { timeout: 15000 });
    expect(toast.success).not.toHaveBeenCalled();
  }, 20000);

  it('AppareilFiche_reloadSucceeds_noReloadWarning', async () => {
    const user = await rendre();
    await user.click(modifier('Caractéristiques techniques'));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(document.activeElement).toBe(modifier('Caractéristiques techniques')));
    expect(toast.error).not.toHaveBeenCalled();
  });

  it('AppareilFiche_abandonBeforeTabSwitch_replacesHistoryAndFocusesTab', async () => {
    const user = await rendre();
    await user.click(modifier('Informations générales'));
    await user.type(screen.getByLabelText('Marque'), 'X');
    await user.click(screen.getByRole('tab', { name: /Contrôles/ }));
    await user.click(screen.getByRole('button', { name: "Abandonner et ouvrir l'onglet « Contrôles »" }));
    await waitFor(() => expect(screen.getByTestId('emplacement')).toHaveTextContent('/appareils/1?onglet=controles'));
    expect(screen.getByTestId('type-navigation')).toHaveTextContent('REPLACE');
    await waitFor(() => expect(document.activeElement).toBe(screen.getByRole('tab', { name: /Contrôles/ })));
  });

  it('AppareilFiche_savePending_tabAndBackDoNothing', async () => {
    let finir: () => void = () => {};
    mock(undefined, { appareil_update: () => new Promise<void>(r => { finir = r; }) });
    const user = await rendre();
    await user.click(modifier('Caractéristiques techniques'));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(screen.getByRole('button', { name: /Enregistrement…/ })).toBeDisabled());
    await user.click(screen.getByRole('tab', { name: /Maintenances/ }));
    await user.click(screen.getByRole('button', { name: /^Appareils$/ }));
    expect(screen.getByTestId('emplacement')).toHaveTextContent(/^\/appareils\/1$/);
    expect(screen.getByRole('region', { name: 'Caractéristiques techniques' })).toBeInTheDocument();
    await act(async () => { finir(); });
    await waitFor(() => expect(modifier('Informations générales')).toBeEnabled());
  });

  it('AppareilFiche_listNotLoaded_backendDuplicateSerialShownInSection', async () => {
    // Liste des appareils indisponible : le contrôle de doublon du backend
    // (`check_numero_serie_unique`) reste la garantie ; son message s'affiche dans la section.
    mock(undefined, {
      appareil_list: () => Promise.reject('database is locked'),
      appareil_update: () => Promise.reject('Ce numéro de série est déjà utilisé par un autre appareil'),
    });
    const user = await rendre();
    await user.click(modifier('Informations générales'));
    const ns = screen.getByLabelText(/Numéro de série/);
    await user.clear(ns);
    await user.type(ns, 'SN-2{Enter}');
    const gen = screen.getByRole('region', { name: 'Informations générales' });
    expect(await within(gen).findByText(/déjà utilisé/)).toBeInTheDocument();
    expect(ns).toHaveValue('SN-2');
  });

  it('AppareilFiche_dateFormatted_JJMMAAAA', async () => {
    const user = await rendre();
    expect(screen.getByText('15/03/2019')).toBeInTheDocument();
    await user.click(modifier('Informations générales'));
    expect(screen.getByLabelText(/Date de mise en service/)).toHaveValue('15/03/2019');
  });
});
