import { describe, it, expect, vi, beforeEach } from 'vitest';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { act } from 'react';
import { Link, useLocation, useNavigationType } from 'react-router';
import { toast } from 'sonner';
import { useQueryClient, type QueryClient } from '@tanstack/react-query';
import { fireEvent, renderWithProviders, screen, waitFor, within } from '../../../test/test-utils';
import TravailleurFiche from '../TravailleurFiche';
import type { Travailleur } from '../../../types/domain';

vi.mock('sonner', () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

// Lot O2 : fiche travailleur modifiable en place, section par section (comme l'établissement, lot O).
const trav: Travailleur = {
  id: 1,
  etablissement_id: 1,
  nom: 'Dupont',
  prenom: 'Jean',
  sexe: 'M',
  date_naissance: '1980-01-15',
  lieu_naissance: 'Paris',
  pays_naissance: 'France',
  fonction: 'MERM',
  date_debut_activite: '2010-06-01',
  categorie_reglementaire: 'A',
  numero_adeli_rpps: '10001234567',
  email: 'jean.dupont@example.com',
  telephone: '06 12 34 56 78',
  numero_securite_sociale: '185037512345641',
  numero_porteur_dosimetrie_passive: 'DP001',
  numero_suivi_medical: 'SM001',
  numero_dosimetrie_operationnelle: null,
  created_at: '2025-01-01T00:00:00Z',
  updated_at: '2025-01-01T00:00:00Z',
};

/** Charge utile de `travailleur_update` quand rien n'est modifié : celle de l'ancienne fenêtre « Modifier ». */
const PAYLOAD_INCHANGE = {
  id: 1,
  etablissementId: 1,
  nom: 'Dupont',
  prenom: 'Jean',
  sexe: 'M',
  dateNaissance: '1980-01-15',
  lieuNaissance: 'Paris',
  paysNaissance: 'France',
  fonction: 'MERM',
  dateDebutActivite: '2010-06-01',
  categorieReglementaire: 'A',
  numeroAdeliRpps: '10001234567',
  email: 'jean.dupont@example.com',
  telephone: '06 12 34 56 78',
  numeroSecuriteSociale: '185037512345641',
  numeroPorteurDosimetriePassive: 'DP001',
  numeroDosimetrieOperationnelle: null,
  numeroSuiviMedical: 'SM001',
};

const calls = (cmd: string) => vi.mocked(invoke).mock.calls.filter(([c]) => c === cmd);
const modifier = (titre: string) => screen.getByRole('button', { name: `Modifier — ${titre}` });

function mock(fiche: (id: number) => Travailleur = () => trav, extra: Record<string, (a: unknown) => unknown> = {}) {
  vi.mocked(invoke).mockImplementation(async (cmd: string, a?: unknown) => {
    if (extra[cmd]) return extra[cmd](a);
    switch (cmd) {
      case 'travailleur_get': return fiche((a as { id: number }).id);
      case 'travailleur_list': return [trav];
      case 'habilitation_get_for_travailleur': return {
        id: 1, travailleur_id: 1, dosimetrie_passive_date: null, dosimetrie_operationnelle_date: null,
        formation_rp_travailleurs_date: null, formation_rp_patients_date: null, visite_medicale_date: null,
        visite_medicale_duree_mois: 12, visite_medicale_date_peremption: null, updated_at: '2025-01-01T00:00:00Z',
        delai_alerte_dosimetrie_passive: null, delai_alerte_dosimetrie_op: null, delai_alerte_formation_rp_trav: null,
        delai_alerte_formation_rp_pat: null, delai_alerte_visite_med: null,
      };
      case 'habilitation_compute': return {
        statut: 'non_validee',
        details: { formation_rp_ok: false, formation_rp_patients_ok: false, dosimetries_ok: false, competences_ok: false, visite_med_ok: false },
      };
      case 'habilitation_config_get': return [];
      case 'formation_list_for_travailleur': return [];
      case 'appareil_list': return [];
      case 'travailleur_appareil_list': return [];
      default: return null;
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

async function rendre(route = '/travailleurs/1') {
  const user = userEvent.setup();
  renderWithProviders(<><TravailleurFiche /><Emplacement /><Link to="/travailleurs/2">Autre fiche</Link></>, { route, path: '/travailleurs/:id' });
  await screen.findByRole('heading', { name: /Jean\s+Dupont/ });
  return user;
}

describe('TravailleurFiche — édition section par section', () => {
  it('TravailleurFiche_noGlobalModifier_eachSectionHasItsOwn', async () => {
    await rendre();
    for (const titre of ['Identité', 'Activité professionnelle', 'Coordonnées', 'Suivi réglementaire']) {
      expect(modifier(titre)).toBeInTheDocument();
    }
    expect(screen.getAllByRole('button', { name: /^Modifier/ })).toHaveLength(4);
    expect(screen.queryByRole('button', { name: 'Modifier' })).not.toBeInTheDocument();
  });

  it.each([
    ['Identité', 'travailleur-nom'],
    ['Activité professionnelle', 'travailleur-fonction'],
    ['Coordonnées', 'travailleur-email'],
    ['Suivi réglementaire', 'travailleur-numeroSecuriteSociale'],
  ])('TravailleurFiche_saveUnchanged_%s_payloadIdenticalToOldWindow', async (titre, premier) => {
    const user = await rendre();
    await user.click(modifier(titre));
    await waitFor(() => expect(document.activeElement).toBe(document.getElementById(premier)));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(calls('travailleur_update')).toHaveLength(1));
    expect(calls('travailleur_update')[0][1]).toEqual(PAYLOAD_INCHANGE);
    await waitFor(() => expect(document.activeElement).toBe(modifier(titre)));
  });

  it('TravailleurFiche_saveCoordonnees_onlyItsFieldsChange', async () => {
    const user = await rendre();
    await user.click(modifier('Coordonnées'));
    const email = screen.getByLabelText('Email');
    await user.clear(email);
    await user.type(email, 'J.Dupont@Clinique.FR{Enter}');
    await waitFor(() => expect(calls('travailleur_update')).toHaveLength(1));
    expect(calls('travailleur_update')[0][1]).toEqual({ ...PAYLOAD_INCHANGE, email: 'j.dupont@clinique.fr' });
  });

  it('TravailleurFiche_saveSuivi_identifiersNormalizedLikeOldWindow', async () => {
    const user = await rendre();
    await user.click(modifier('Suivi réglementaire'));
    const nss = screen.getByLabelText(/N° sécurité sociale/);
    await user.clear(nss);
    await user.type(nss, '2 85 03 75 123 456 88');
    const op = screen.getByLabelText(/N° dosimétrie opérationnelle/);
    await user.type(op, '  OP-7  {Enter}');
    await waitFor(() => expect(calls('travailleur_update')).toHaveLength(1));
    expect(calls('travailleur_update')[0][1]).toEqual({ ...PAYLOAD_INCHANGE, numeroSecuriteSociale: '285037512345688', numeroDosimetrieOperationnelle: 'OP-7' });
  });

  it('TravailleurFiche_invalidSavedValueElsewhere_correctedInOpenSection', async () => {
    // Téléphone enregistré invalide (donnée ancienne ou importée) : proposé à la correction.
    mock(() => ({ ...trav, telephone: '06 12' }));
    const user = await rendre();
    await user.click(modifier('Identité'));
    const identite = screen.getByRole('region', { name: 'Identité' });
    const tel = within(identite).getByLabelText('Téléphone (section « Coordonnées »)');
    expect(tel).toHaveValue('06 12');
    await user.click(within(identite).getByRole('button', { name: /Enregistrer/ }));
    expect(await within(identite).findByText(/Certains champs sont à corriger/)).toBeInTheDocument();
    expect(document.activeElement).toBe(tel);
    expect(calls('travailleur_update')).toHaveLength(0);
    await user.clear(tel);
    await user.type(tel, '06 12 34 56 78{Enter}');
    await waitFor(() => expect(calls('travailleur_update')).toHaveLength(1));
    expect(calls('travailleur_update')[0][1]).toEqual(PAYLOAD_INCHANGE);
  });

  it('TravailleurFiche_invalidSavedValuesInTwoSections_neverTrapped', async () => {
    let stocke: Travailleur = { ...trav, numero_securite_sociale: '123', numero_adeli_rpps: '12' };
    mock(() => stocke, {
      travailleur_update: a => {
        const p = a as Record<string, string | null>;
        stocke = { ...stocke, numero_securite_sociale: p.numeroSecuriteSociale, numero_adeli_rpps: p.numeroAdeliRpps };
        return null;
      },
    });
    const user = await rendre();
    await user.click(modifier('Coordonnées'));
    const coord = screen.getByRole('region', { name: 'Coordonnées' });
    const nss = within(coord).getByLabelText(/N° sécurité sociale \(section « Suivi réglementaire »\)/);
    const adeli = within(coord).getByLabelText(/N° ADELI \/ RPPS \(section « Activité professionnelle »\)/);
    await user.clear(nss);
    await user.type(nss, '185037512345641');
    await user.clear(adeli);
    await user.type(adeli, '10001234567');
    await user.click(within(coord).getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(calls('travailleur_update')).toHaveLength(1));
    expect(calls('travailleur_update')[0][1]).toEqual(PAYLOAD_INCHANGE);
    await waitFor(() => expect(modifier('Identité')).toBeEnabled());
    await user.click(modifier('Identité'));
    expect(screen.queryByText(/Valeurs enregistrées à corriger/)).not.toBeInTheDocument();
  });

  it('TravailleurFiche_invalidSavedValueInOwnSection_noCorrectionBlock', async () => {
    mock(() => ({ ...trav, telephone: '06 12' }));
    const user = await rendre();
    await user.click(modifier('Coordonnées'));
    expect(screen.queryByText(/Valeurs enregistrées à corriger/)).not.toBeInTheDocument();
    expect(screen.getByLabelText('Téléphone')).toHaveValue('06 12');
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    expect(await screen.findByText(/Certains champs sont à corriger/)).toBeInTheDocument();
    expect(calls('travailleur_update')).toHaveLength(0);
  });

  it('TravailleurFiche_birthDateMakesStoredStartInvalid_startOfferedForCorrection', async () => {
    // Début d'activité (autre section) contrôlé par rapport à la naissance : une naissance
    // saisie après 1996 rend le début enregistré (2010) antérieur aux 14 ans.
    const user = await rendre();
    await user.click(modifier('Identité'));
    const identite = screen.getByRole('region', { name: 'Identité' });
    const naissance = screen.getByLabelText(/Date de naissance/);
    await user.clear(naissance);
    await user.type(naissance, '15/01/2000');
    const debut = await within(identite).findByLabelText(/Date de début d'activité \(section « Activité professionnelle »\)/);
    await user.click(within(identite).getByRole('button', { name: /Enregistrer/ }));
    expect(await within(identite).findByText(/antérieure aux 14 ans du travailleur/)).toBeInTheDocument();
    expect(calls('travailleur_update')).toHaveLength(0);
    await user.clear(debut);
    await user.type(debut, '01/09/2020');
    await user.click(within(identite).getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(calls('travailleur_update')).toHaveLength(1));
    expect(calls('travailleur_update')[0][1]).toEqual({ ...PAYLOAD_INCHANGE, dateNaissance: '2000-01-15', dateDebutActivite: '2020-09-01' });
  });

  it('TravailleurFiche_correctionTypedThenOwnInputFixed_correctionStaysVisibleAndSent', async () => {
    // Revue sécurité O2 : la naissance saisie rend le début enregistré invalide, l'utilisateur
    // corrige le début, puis rectifie la naissance (le début enregistré redevient valide) : la
    // correction saisie ne disparaît pas de l'écran sans être envoyée.
    const user = await rendre();
    await user.click(modifier('Identité'));
    const identite = screen.getByRole('region', { name: 'Identité' });
    const naissance = screen.getByLabelText(/Date de naissance/);
    await user.clear(naissance);
    await user.type(naissance, '15/01/2000');
    const debut = await within(identite).findByLabelText(/Date de début d'activité \(section « Activité professionnelle »\)/);
    await user.clear(debut);
    await user.type(debut, '01/09/2020');
    await user.clear(naissance);
    await user.type(naissance, '15/01/1981');
    expect(within(identite).getByLabelText(/Date de début d'activité \(section « Activité professionnelle »\)/)).toBeInTheDocument();
    await user.click(within(identite).getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(calls('travailleur_update')).toHaveLength(1));
    expect(calls('travailleur_update')[0][1]).toEqual({ ...PAYLOAD_INCHANGE, dateNaissance: '1981-01-15', dateDebutActivite: '2020-09-01' });
  });

  it('TravailleurFiche_abandonedInputOfOtherSection_neverSent', async () => {
    const user = await rendre();
    await user.click(modifier('Identité'));
    const nom = screen.getByLabelText(/^Nom/);
    await user.clear(nom);
    await user.type(nom, 'Martin');
    await user.click(modifier('Coordonnées'));
    const identite = screen.getByRole('region', { name: 'Identité' });
    expect(within(identite).getByRole('alert')).toHaveTextContent('Les modifications de « Identité » ne sont pas enregistrées.');
    await user.click(screen.getByRole('button', { name: 'Abandonner et modifier « Coordonnées »' }));
    expect(within(identite).getByText('DUPONT')).toBeInTheDocument();
    const tel = screen.getByLabelText('Téléphone');
    await user.clear(tel);
    await user.type(tel, '07 00 00 00 00{Enter}');
    await waitFor(() => expect(calls('travailleur_update')).toHaveLength(1));
    expect(calls('travailleur_update')[0][1]).toEqual({ ...PAYLOAD_INCHANGE, telephone: '07 00 00 00 00' });
  });

  it('TravailleurFiche_savePending_otherModifierButtonsDisabled', async () => {
    let finir: () => void = () => {};
    mock(undefined, { travailleur_update: () => new Promise<void>(r => { finir = r; }) });
    const user = await rendre();
    await user.click(modifier('Identité'));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(screen.getByRole('button', { name: /Enregistrement…/ })).toBeDisabled());
    expect(modifier('Coordonnées')).toBeDisabled();
    expect(modifier('Suivi réglementaire')).toBeDisabled();
    await act(async () => { finir(); });
    await waitFor(() => expect(modifier('Coordonnées')).toBeEnabled());
  });

  it('TravailleurFiche_dirtySection_guardBeforeTabSwitch', async () => {
    const user = await rendre();
    await user.click(modifier('Suivi réglementaire'));
    await user.type(screen.getByLabelText(/N° suivi médical/), 'X');
    await user.click(screen.getByRole('button', { name: /Habilitation/ }));
    const suivi = screen.getByRole('region', { name: 'Suivi réglementaire' });
    expect(within(suivi).getByRole('alert')).toHaveTextContent('Les modifications de « Suivi réglementaire » ne sont pas enregistrées.');
    expect(screen.queryByText("Items d'habilitation")).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: "Abandonner et ouvrir l'onglet « Habilitation »" }));
    expect(await screen.findByText("Items d'habilitation")).toBeInTheDocument();
    expect(screen.getByTestId('emplacement')).toHaveTextContent('/travailleurs/1?tab=hab');
    // Retour : section refermée, valeur enregistrée.
    await user.click(screen.getByRole('button', { name: /Données personnelles/ }));
    expect(await screen.findByText('SM001')).toBeInTheDocument();
    expect(modifier('Suivi réglementaire')).toBeEnabled();
    expect(calls('travailleur_update')).toHaveLength(0);
  });

  it('TravailleurFiche_abandonBeforeTabSwitch_replacesHistoryAndFocusesTab', async () => {
    const user = await rendre();
    await user.click(modifier('Coordonnées'));
    await user.type(screen.getByLabelText('Email'), 'x');
    await user.click(screen.getByRole('button', { name: /Habilitation/ }));
    await user.click(screen.getByRole('button', { name: "Abandonner et ouvrir l'onglet « Habilitation »" }));
    await waitFor(() => expect(screen.getByTestId('emplacement')).toHaveTextContent('/travailleurs/1?tab=hab'));
    expect(screen.getByTestId('type-navigation')).toHaveTextContent('REPLACE');
    await waitFor(() => expect(document.activeElement).toBe(document.getElementById('onglet-travailleur-hab')));
  });

  it('TravailleurFiche_openedFieldHiddenUnderStickyHeader_isRecentred', async () => {
    const user = await rendre();
    const racine = (document.scrollingElement || document.documentElement) as HTMLElement;
    let defilement = 500;
    Object.defineProperty(racine, 'scrollTop', { configurable: true, get: () => defilement, set: (v: number) => { defilement = v; } });
    // Le champ s'ouvre à 13 px du haut, sous l'en-tête collant de la page.
    const spy = vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockImplementation(function (this: HTMLElement) {
      const top = this.id === 'travailleur-email' ? 13 : 300;
      return { top, bottom: top + 40, left: 0, right: 100, width: 100, height: 40, x: 0, y: top, toJSON: () => ({}) } as DOMRect;
    });
    try {
      await user.click(modifier('Coordonnées'));
      await waitFor(() => expect(document.activeElement).toBe(document.getElementById('travailleur-email')));
      // Recentré à la main : 500 + (13 - (innerHeight - 40) / 2).
      await waitFor(() => expect(defilement).toBe(500 + 13 - (window.innerHeight - 40) / 2));
    } finally {
      spy.mockRestore();
      delete (racine as unknown as Record<string, unknown>).scrollTop;
    }
  });

  it('TravailleurFiche_savePending_tabAndBackDoNothing', async () => {
    let finir: () => void = () => {};
    mock(undefined, { travailleur_update: () => new Promise<void>(r => { finir = r; }) });
    const user = await rendre();
    await user.click(modifier('Coordonnées'));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(screen.getByRole('button', { name: /Enregistrement…/ })).toBeDisabled());
    await user.click(screen.getByRole('button', { name: /Habilitation/ }));
    await user.click(screen.getByRole('button', { name: /^Travailleurs$/ }));
    expect(screen.getByTestId('emplacement')).toHaveTextContent(/^\/travailleurs\/1$/);
    expect(screen.getByRole('region', { name: 'Coordonnées' })).toBeInTheDocument();
    await act(async () => { finir(); });
    await waitFor(() => expect(modifier('Identité')).toBeEnabled());
  });

  it('TravailleurFiche_reloadFailsRightAfterSave_userToldSavedButNotReloaded', async () => {
    let getEchoue = false;
    mock(() => {
      if (getEchoue) throw 'database is locked';
      return trav;
    }, { travailleur_update: () => { getEchoue = true; return null; } });
    const user = await rendre();
    await user.click(modifier('Coordonnées'));
    await user.type(screen.getByLabelText('Email'), 'x');
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(toast.error).toHaveBeenCalledWith(expect.stringMatching(/^Modifications enregistrées, mais la fiche n'a pas pu être rechargée/)), { timeout: 15000 });
  }, 20000);

  it('TravailleurFiche_cleanSection_tabSwitchClosesIt', async () => {
    const user = await rendre();
    await user.click(modifier('Coordonnées'));
    await user.click(screen.getByRole('button', { name: /Habilitation/ }));
    expect(await screen.findByText("Items d'habilitation")).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: /Données personnelles/ }));
    // Plus en édition au retour.
    expect(await screen.findByRole('button', { name: 'Modifier — Coordonnées' })).toBeInTheDocument();
    expect(screen.queryByLabelText('Email')).not.toBeInTheDocument();
  });

  it('TravailleurFiche_dirtySection_guardBeforeBackToList', async () => {
    const user = await rendre();
    await user.click(modifier('Coordonnées'));
    await user.type(screen.getByLabelText('Email'), 'x');
    await user.click(screen.getByRole('button', { name: /^Travailleurs$/ }));
    expect(screen.getByTestId('emplacement')).toHaveTextContent('/travailleurs/1');
    expect(within(screen.getByRole('region', { name: 'Coordonnées' })).getByRole('alert')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Continuer la saisie' }));
    expect(screen.getByLabelText('Email')).toHaveValue('jean.dupont@example.comx');
  });

  it('TravailleurFiche_otherWorkerOpened_sectionNeverCarriedOver', async () => {
    // Même composant, autre travailleur (lien d'une autre page) : section refermée, jamais la
    // saisie ni la section ouverte du précédent.
    mock(id => (id === 2 ? { ...trav, id: 2, nom: 'Martin', prenom: 'Paul', email: 'paul@x.fr' } : trav));
    const user = await rendre();
    await user.click(modifier('Coordonnées'));
    await user.click(screen.getByRole('link', { name: 'Autre fiche' }));
    await screen.findByRole('heading', { name: /Paul\s+Martin/ });
    expect(screen.queryByLabelText('Email')).not.toBeInTheDocument();
    await user.click(modifier('Coordonnées'));
    expect(screen.getByLabelText('Email')).toHaveValue('paul@x.fr');
  });

  it('TravailleurFiche_escape_cancelsAndKeepsSavedValue', async () => {
    const user = await rendre();
    await user.click(modifier('Identité'));
    const prenom = screen.getByLabelText(/^Prénom/);
    await user.clear(prenom);
    await user.type(prenom, 'Paul{Escape}');
    expect(screen.queryByLabelText(/^Prénom/)).not.toBeInTheDocument();
    expect(within(screen.getByRole('region', { name: 'Identité' })).getByText('Jean')).toBeInTheDocument();
    expect(calls('travailleur_update')).toHaveLength(0);
  });

  it('TravailleurFiche_blurFormattingOnly_notDirty', async () => {
    const user = await rendre();
    await user.click(modifier('Coordonnées'));
    const tel = screen.getByLabelText('Téléphone');
    await user.clear(tel);
    await user.type(tel, '0612345678');
    await user.tab();
    expect(tel).toHaveValue('06 12 34 56 78');
    await user.click(modifier('Identité'));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.getByLabelText(/^Nom/)).toBeInTheDocument();
  });

  it('TravailleurFiche_backendError_shownInSectionAndInputKept', async () => {
    mock(undefined, { travailleur_update: () => Promise.reject('database is locked') });
    const user = await rendre();
    await user.click(modifier('Identité'));
    const lieu = screen.getByLabelText('Lieu de naissance');
    await user.clear(lieu);
    await user.type(lieu, 'Lyon{Enter}');
    const identite = screen.getByRole('region', { name: 'Identité' });
    expect(await within(identite).findByText(/Impossible d'enregistrer les modifications/)).toBeInTheDocument();
    expect(lieu).toHaveValue('Lyon');
  });

  it('TravailleurFiche_reloadFailedAfterSave_nextSaveNeverSendsStaleValues', async () => {
    let getEchoue = false;
    mock(() => {
      if (getEchoue) throw 'database is locked';
      return trav;
    }, { travailleur_update: () => { getEchoue = true; return null; } });
    const user = await rendre();
    await user.click(modifier('Identité'));
    const nom = screen.getByLabelText(/^Nom/);
    await user.clear(nom);
    await user.type(nom, 'Martin{Enter}');
    await waitFor(() => expect(calls('travailleur_update')).toHaveLength(1));
    await waitFor(() => expect(modifier('Coordonnées')).toBeEnabled());
    await user.click(modifier('Coordonnées'));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    const coord = screen.getByRole('region', { name: 'Coordonnées' });
    expect(await within(coord).findByText(/n'ont pas pu être rechargées/)).toBeInTheDocument();
    expect(calls('travailleur_update')).toHaveLength(1);
  });

  it('TravailleurFiche_invalidatedReloadFailed_saveNeverSendsStaleValues', async () => {
    let getEchoue = false;
    let qc: QueryClient | null = null;
    function Sonde() { qc = useQueryClient(); return null; }
    mock(() => {
      if (getEchoue) throw 'database is locked';
      return trav;
    });
    const user = userEvent.setup();
    renderWithProviders(<><Sonde /><TravailleurFiche /></>, { route: '/travailleurs/1', path: '/travailleurs/:id' });
    await screen.findByRole('heading', { name: /Jean\s+Dupont/ });
    getEchoue = true;
    await act(async () => { await qc!.invalidateQueries({ queryKey: ['travailleur'] }); });
    await user.click(modifier('Coordonnées'));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    const coord = screen.getByRole('region', { name: 'Coordonnées' });
    expect(await within(coord).findByText(/n'ont pas pu être rechargées/)).toBeInTheDocument();
    expect(calls('travailleur_update')).toHaveLength(0);
  });

  it('TravailleurFiche_saveInvalidates_ficheListAndNumericKey', async () => {
    const user = await rendre();
    const avant = calls('travailleur_get').length;
    await user.click(modifier('Coordonnées'));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(calls('travailleur_get').length).toBeGreaterThan(avant));
  });

  it('TravailleurFiche_errorBanner_disappearsWhenAllErrorsFixed', async () => {
    mock(() => ({ ...trav, telephone: '06 12' }));
    const user = await rendre();
    await user.click(modifier('Suivi réglementaire'));
    const suivi = screen.getByRole('region', { name: 'Suivi réglementaire' });
    await user.click(within(suivi).getByRole('button', { name: /Enregistrer/ }));
    expect(await within(suivi).findByText(/Certains champs sont à corriger/)).toBeInTheDocument();
    const tel = within(suivi).getByLabelText('Téléphone (section « Coordonnées »)');
    await user.clear(tel);
    await user.type(tel, '06 12 34 56 78');
    await waitFor(() => expect(within(suivi).queryByText(/Certains champs sont à corriger/)).not.toBeInTheDocument());
  });
  it('TravailleurFiche_legacyListValues_shownAndKeptWhenAnotherFieldSaved', async () => {
    // Valeurs hors des listes (donnée ancienne ou importée) : jamais effacées par une section.
    mock(() => ({ ...trav, sexe: 'H', fonction: 'Médecin du travail', categorie_reglementaire: 'Non classé' }));
    const user = await rendre();
    const identite = screen.getByRole('region', { name: 'Identité' });
    expect(within(identite).getByText('H')).toBeInTheDocument();
    await user.click(modifier('Identité'));
    expect(screen.getByLabelText('Sexe')).toHaveDisplayValue('H (non pris en charge)');
    const lieu = screen.getByLabelText('Lieu de naissance');
    await user.clear(lieu);
    await user.type(lieu, 'Lyon{Enter}');
    await waitFor(() => expect(calls('travailleur_update')).toHaveLength(1));
    expect(calls('travailleur_update')[0][1]).toEqual({
      ...PAYLOAD_INCHANGE, lieuNaissance: 'Lyon', sexe: 'H', fonction: 'Médecin du travail', categorieReglementaire: 'Non classé',
    });
    await waitFor(() => expect(modifier('Activité professionnelle')).toBeEnabled());
    await user.click(modifier('Activité professionnelle'));
    expect(screen.getByLabelText('Fonction')).toHaveDisplayValue('Médecin du travail (non pris en charge)');
    expect(screen.getByLabelText('Catégorie réglementaire')).toHaveDisplayValue('Non classé (non pris en charge)');
  });

  it('TravailleurFiche_doubleSubmitBeforeRender_sentOnce', async () => {
    const user = await rendre();
    await user.click(modifier('Coordonnées'));
    const form = document.getElementById('section-coordonnees-form')!;
    act(() => {
      fireEvent.submit(form);
      fireEvent.submit(form);
    });
    await waitFor(() => expect(modifier('Coordonnées')).toBeInTheDocument());
    expect(calls('travailleur_update')).toHaveLength(1);
  });
});
