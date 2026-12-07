import { describe, it, expect, vi, beforeEach } from 'vitest';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { act } from 'react';
import { useQueryClient, type QueryClient } from '@tanstack/react-query';
import { renderWithProviders, screen, waitFor, within } from '../../../test/test-utils';
import Etablissement from '../Etablissement';
import type { Etablissement as EtablissementT } from '../../../types/domain';

// Lot O : édition en place, section par section (fiche établissement).
const etab: EtablissementT = {
  id: 1,
  denomination: 'Clinique Saint-Louis',
  statut_juridique: 'SAS',
  siret: '73282932000074',
  adresse: '10 rue de la Paix',
  code_postal: '75002',
  ville: 'Paris',
  telephone: '04 72 12 34 56',
  email: 'contact@clinique.fr',
  site_internet: 'www.clinique.fr',
  kbis_chemin: null,
  created_at: '2020-01-01',
  updated_at: '2024-01-01',
  numero_enregistrement: 'N-1',
  enregistrement_date_echeance: '2029-03-31',
  irsn_date_envoi: '2026-01-15',
  irsn_date_echeance: '2027-01-15',
};

/** Charge utile complète d'`etablissement_update` quand rien n'est modifié (comme avant le lot O). */
const PAYLOAD_INCHANGE = {
  id: 1,
  denomination: 'Clinique Saint-Louis',
  statutJuridique: 'SAS',
  siret: '73282932000074',
  adresse: '10 rue de la Paix',
  codePostal: '75002',
  ville: 'Paris',
  telephone: '04 72 12 34 56',
  email: 'contact@clinique.fr',
  siteInternet: 'www.clinique.fr',
  echeances: {
    numeroEnregistrement: 'N-1',
    enregistrementDateEcheance: '2029-03-31',
    irsnDateEnvoi: '2026-01-15',
    irsnDateEcheance: '2027-01-15',
  },
};

const calls = (cmd: string) => vi.mocked(invoke).mock.calls.filter(([c]) => c === cmd);
const modifier = (titre: string) => screen.getByRole('button', { name: `Modifier — ${titre}` });

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(invoke).mockImplementation(async (cmd: string) => {
    switch (cmd) {
      case 'etablissement_get': return etab;
      case 'document_list_for_entity': return [];
      case 'habilitation_config_get': return [];
      default: return undefined;
    }
  });
});

async function rendre() {
  const user = userEvent.setup();
  renderWithProviders(<Etablissement />, { route: '/etablissement' });
  await screen.findByText('Clinique Saint-Louis');
  return user;
}

describe('Etablissement — édition section par section', () => {
  it('Etablissement_noGlobalModifier_eachSectionHasItsOwn', async () => {
    await rendre();
    for (const titre of ['Identification', 'Coordonnées', 'Adresse', "Numéro d'enregistrement", 'Inventaire IRSN', 'Rappels des appareils']) {
      expect(modifier(titre)).toBeInTheDocument();
    }
    // Le seul texte « Modifier » est celui des boutons de section (plus de bouton global en haut).
    expect(screen.getAllByRole('button', { name: /^Modifier/ })).toHaveLength(6);
    expect(screen.queryByRole('button', { name: 'Modifier' })).not.toBeInTheDocument();
  });

  it.each([
    ['Identification', 'etab-denomination'],
    ['Coordonnées', 'etab-telephone'],
    ['Adresse', 'etab-adresse'],
    ["Numéro d'enregistrement", 'etab-numero_enregistrement'],
    ['Inventaire IRSN', 'etab-irsn_date_envoi'],
  ])('Etablissement_saveUnchanged_%s_payloadIdenticalToBefore', async (titre, premier) => {
    const user = await rendre();
    await user.click(modifier(titre));
    await waitFor(() => expect(document.activeElement).toBe(document.getElementById(premier)));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(calls('etablissement_update')).toHaveLength(1));
    expect(calls('etablissement_update')[0][1]).toEqual(PAYLOAD_INCHANGE);
    await waitFor(() => expect(document.activeElement).toBe(modifier(titre)));
  });

  it('Etablissement_saveCoordonnees_onlyItsFieldsChange', async () => {
    const user = await rendre();
    await user.click(modifier('Coordonnées'));
    const email = screen.getByLabelText('Email');
    await user.clear(email);
    await user.type(email, 'Accueil@Clinique.FR{Enter}');
    await waitFor(() => expect(calls('etablissement_update')).toHaveLength(1));
    expect(calls('etablissement_update')[0][1]).toEqual({ ...PAYLOAD_INCHANGE, email: 'accueil@clinique.fr' });
  });

  it('Etablissement_invalidSavedValueElsewhere_correctedInOpenSection', async () => {
    // Valeur enregistrée invalide dans une autre section (donnée ancienne, restaurée ou importée) :
    // le backend refuserait tout ; elle est proposée à la correction dans la section ouverte.
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'etablissement_get': return { ...etab, code_postal: '750' };
        case 'document_list_for_entity': return [];
        default: return undefined;
      }
    });
    const user = await rendre();
    await user.click(modifier('Identification'));
    const identification = screen.getByRole('region', { name: 'Identification' });
    const cp = within(identification).getByLabelText('Code postal (section « Adresse »)');
    expect(cp).toHaveValue('750');
    // Non corrigée : message sous le champ, aucun appel.
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(document.activeElement).toBe(cp));
    expect(calls('etablissement_update')).toHaveLength(0);
    await user.clear(cp);
    await user.type(cp, '75002{Enter}');
    await waitFor(() => expect(calls('etablissement_update')).toHaveLength(1));
    expect(calls('etablissement_update')[0][1]).toEqual({ ...PAYLOAD_INCHANGE, codePostal: '75002' });
  });

  it('Etablissement_invalidSavedValuesInTwoSections_neverTrapped', async () => {
    // Avant : chaque section renvoyait vers l'autre, plus rien ne s'enregistrait (IRSN compris).
    let stocke: EtablissementT = { ...etab, siret: '123', code_postal: '750' };
    vi.mocked(invoke).mockImplementation(async (cmd: string, a?: unknown) => {
      switch (cmd) {
        case 'etablissement_get': return stocke;
        case 'document_list_for_entity': return [];
        case 'etablissement_update': {
          const p = a as Record<string, unknown>;
          stocke = { ...stocke, siret: p.siret as string, code_postal: p.codePostal as string };
          return undefined;
        }
        default: return undefined;
      }
    });
    const user = await rendre();
    await user.click(modifier('Inventaire IRSN'));
    const irsn = screen.getByRole('region', { name: 'Inventaire IRSN' });
    const siret = within(irsn).getByLabelText('Numéro SIRET (section « Identification »)');
    const cp = within(irsn).getByLabelText('Code postal (section « Adresse »)');
    await user.clear(siret);
    await user.type(siret, '73282932000074');
    await user.clear(cp);
    await user.type(cp, '75002');
    await user.click(within(irsn).getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(calls('etablissement_update')).toHaveLength(1));
    expect(calls('etablissement_update')[0][1]).toEqual(PAYLOAD_INCHANGE);
    // Plus rien à corriger : les sections s'ouvrent sans bloc de correction.
    await waitFor(() => expect(modifier('Identification')).toBeEnabled());
    await user.click(modifier('Identification'));
    expect(screen.queryByText(/Valeurs enregistrées à corriger/)).not.toBeInTheDocument();
  });

  it('Etablissement_invalidSavedValueInOwnSection_noCorrectionBlock', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'etablissement_get': return { ...etab, code_postal: '750' };
        case 'document_list_for_entity': return [];
        default: return undefined;
      }
    });
    const user = await rendre();
    await user.click(modifier('Adresse'));
    expect(screen.queryByText(/Valeurs enregistrées à corriger/)).not.toBeInTheDocument();
    expect(screen.getByLabelText('Code postal')).toHaveValue('750');
  });

  it('Etablissement_invalidSavedStatutElsewhere_correctedInOpenSection', async () => {
    // Statut hors liste (donnée ancienne ou restaurée) : le backend refuserait toute section.
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'etablissement_get': return { ...etab, statut_juridique: 'SNC' };
        case 'document_list_for_entity': return [];
        default: return undefined;
      }
    });
    const user = await rendre();
    await user.click(modifier('Coordonnées'));
    const coord = screen.getByRole('region', { name: 'Coordonnées' });
    const statut = within(coord).getByLabelText('Statut juridique (section « Identification »)');
    expect(statut).toHaveValue('SNC');
    expect(within(coord).getByRole('option', { name: 'SNC (non pris en charge)' })).toBeDisabled();
    await user.click(within(coord).getByRole('button', { name: /Enregistrer/ }));
    expect(await within(coord).findByText(/Statut juridique non pris en charge/)).toBeInTheDocument();
    expect(document.activeElement).toBe(statut);
    expect(calls('etablissement_update')).toHaveLength(0);
    await user.selectOptions(statut, 'SARL');
    await user.click(within(coord).getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(calls('etablissement_update')).toHaveLength(1));
    expect(calls('etablissement_update')[0][1]).toEqual({ ...PAYLOAD_INCHANGE, statutJuridique: 'SARL' });
  });

  it('Etablissement_invalidSavedStatutInOwnSection_errorShownNoCall', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'etablissement_get': return { ...etab, statut_juridique: 'SNC' };
        case 'document_list_for_entity': return [];
        default: return undefined;
      }
    });
    const user = await rendre();
    await user.click(modifier('Identification'));
    expect(screen.queryByText(/Valeurs enregistrées à corriger/)).not.toBeInTheDocument();
    const statut = screen.getByLabelText('Statut juridique');
    expect(statut).toHaveValue('SNC');
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    expect(await screen.findByText(/Statut juridique non pris en charge/)).toBeInTheDocument();
    expect(calls('etablissement_update')).toHaveLength(0);
  });

  it('Etablissement_invalidSavedIrsnEnvoiElsewhere_echeanceShownWithIt', async () => {
    // Date d'envoi invalide corrigée ailleurs : l'échéance (contrôlée par rapport à l'envoi) est
    // proposée avec elle, sinon son erreur resterait cachée et le backend refuserait tout.
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'etablissement_get': return { ...etab, irsn_date_envoi: 'abc', irsn_date_echeance: '2025-06-01' };
        case 'document_list_for_entity': return [];
        default: return undefined;
      }
    });
    const user = await rendre();
    await user.click(modifier('Identification'));
    const identification = screen.getByRole('region', { name: 'Identification' });
    const envoi = within(identification).getByLabelText("Date d'envoi de l'inventaire IRSN (section « Inventaire IRSN »)");
    const echeance = within(identification).getByLabelText("Date d'échéance de l'inventaire IRSN (section « Inventaire IRSN »)");
    await user.clear(envoi);
    await user.type(envoi, '15/01/2026');
    await user.click(within(identification).getByRole('button', { name: /Enregistrer/ }));
    expect(await within(identification).findByText(/doit être postérieure à sa date d'envoi/)).toBeInTheDocument();
    expect(calls('etablissement_update')).toHaveLength(0);
    await user.clear(echeance);
    await user.type(echeance, '15/01/2027');
    await user.click(within(identification).getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(calls('etablissement_update')).toHaveLength(1));
    expect(calls('etablissement_update')[0][1]).toEqual(PAYLOAD_INCHANGE);
  });

  it('Etablissement_invalidatedReloadFailed_saveNeverSendsStaleValues', async () => {
    // Fiche invalidée (import, restauration) puis rechargement échoué : le cache est périmé,
    // l'enregistrer écraserait les valeurs importées.
    let getEchoue = false;
    let qc: QueryClient | null = null;
    function Sonde() { qc = useQueryClient(); return null; }
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'etablissement_get':
          if (getEchoue) throw 'database is locked';
          return etab;
        case 'document_list_for_entity': return [];
        default: return undefined;
      }
    });
    const user = userEvent.setup();
    renderWithProviders(<><Sonde /><Etablissement /></>, { route: '/etablissement' });
    await screen.findByText('Clinique Saint-Louis');
    getEchoue = true;
    await act(async () => { await qc!.invalidateQueries({ queryKey: ['etablissement'] }); });
    await user.click(modifier('Adresse'));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    const adresse = screen.getByRole('region', { name: 'Adresse' });
    expect(await within(adresse).findByText(/n'ont pas pu être rechargées/)).toBeInTheDocument();
    expect(calls('etablissement_update')).toHaveLength(0);
  });

  it('Etablissement_reloadFailedAfterSave_nextSaveNeverSendsStaleValues', async () => {
    // Rechargement échoué après un enregistrement : le cache garde l'ancienne dénomination ;
    // enregistrer une autre section ne doit pas la renvoyer (elle effacerait la nouvelle).
    let getEchoue = false;
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'etablissement_get':
          if (getEchoue) throw 'database is locked';
          return etab;
        case 'document_list_for_entity': return [];
        case 'etablissement_update': getEchoue = true; return undefined;
        default: return undefined;
      }
    });
    const user = await rendre();
    await user.click(modifier('Identification'));
    const denom = screen.getByLabelText(/Dénomination/);
    await user.clear(denom);
    await user.type(denom, 'Clinique du Parc{Enter}');
    await waitFor(() => expect(calls('etablissement_update')).toHaveLength(1));
    await waitFor(() => expect(modifier('Coordonnées')).toBeEnabled());
    await user.click(modifier('Coordonnées'));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    const coord = screen.getByRole('region', { name: 'Coordonnées' });
    expect(await within(coord).findByText(/n'ont pas pu être rechargées/)).toBeInTheDocument();
    expect(calls('etablissement_update')).toHaveLength(1);
  });

  it('Etablissement_delaisConfigLoadedAfterTyping_untouchedDelaysNotOverwritten', async () => {
    let charger: (v: unknown) => void = () => {};
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'etablissement_get': return etab;
        case 'document_list_for_entity': return [];
        case 'habilitation_config_get': return new Promise(r => { charger = r; });
        default: return undefined;
      }
    });
    const user = await rendre();
    await user.click(modifier('Rappels des appareils'));
    const vti = screen.getByLabelText(/Vérification technique interne \(mois\)/);
    await user.clear(vti);
    await user.type(vti, '2');
    // Délai CQ enregistré (1 mois) chargé APRÈS la frappe : le formulaire garde 2 (défaut).
    charger([{ item_type: 'controle_qualite', delai_alerte_mois: 1 }]);
    await waitFor(() => expect(calls('habilitation_config_get').length).toBeGreaterThan(0));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(calls('habilitation_alerte_propagate')).toHaveLength(1));
    expect(calls('habilitation_alerte_propagate')[0][1]).toMatchObject({ itemType: 'vt_interne', delaiMois: 2 });
  });

  it('Etablissement_siretReadMode_formattedInIdentificationAndKbis', async () => {
    await rendre();
    expect(within(screen.getByRole('region', { name: 'Identification' })).getByText('732 829 320 00074')).toBeInTheDocument();
    expect(screen.getAllByText('732 829 320 00074')).toHaveLength(2);
  });

  it('Etablissement_abandonedInputOfOtherSection_neverSent', async () => {
    const user = await rendre();
    await user.click(modifier('Identification'));
    const denom = screen.getByLabelText(/Dénomination/);
    await user.clear(denom);
    await user.type(denom, 'Clinique du Parc');
    await user.click(modifier('Coordonnées'));
    await user.click(screen.getByRole('button', { name: 'Abandonner et modifier « Coordonnées »' }));
    const tel = screen.getByLabelText('Téléphone');
    await user.clear(tel);
    await user.type(tel, '04 72 00 00 00{Enter}');
    await waitFor(() => expect(calls('etablissement_update')).toHaveLength(1));
    expect(calls('etablissement_update')[0][1]).toEqual({ ...PAYLOAD_INCHANGE, telephone: '04 72 00 00 00' });
  });

  it('Etablissement_savePending_otherModifierButtonsDisabled', async () => {
    let terminer: () => void = () => {};
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'etablissement_get': return etab;
        case 'document_list_for_entity': return [];
        case 'etablissement_update': return new Promise<void>(r => { terminer = r; });
        default: return undefined;
      }
    });
    const user = await rendre();
    await user.click(modifier('Identification'));
    await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
    await waitFor(() => expect(screen.getByRole('button', { name: /Enregistrement…/ })).toBeDisabled());
    expect(modifier('Coordonnées')).toBeDisabled();
    expect(modifier('Inventaire IRSN')).toBeDisabled();
    terminer();
    await waitFor(() => expect(modifier('Coordonnées')).toBeEnabled());
  });

  it('Etablissement_dirtySection_guardBeforeOpeningAnother', async () => {
    const user = await rendre();
    await user.click(modifier('Identification'));
    const denom = screen.getByLabelText(/Dénomination/);
    await user.clear(denom);
    await user.type(denom, 'Clinique du Parc');
    await user.click(modifier('Inventaire IRSN'));

    const identification = screen.getByRole('region', { name: 'Identification' });
    expect(within(identification).getByRole('alert')).toHaveTextContent('Les modifications de « Identification » ne sont pas enregistrées.');
    expect(document.getElementById('etab-irsn_date_envoi')).toBeNull();

    await user.click(screen.getByRole('button', { name: 'Abandonner et modifier « Inventaire IRSN »' }));
    expect(document.getElementById('etab-irsn_date_envoi')).not.toBeNull();
    // La lecture montre la valeur enregistrée, pas la saisie abandonnée.
    expect(within(identification).getByText('Clinique Saint-Louis')).toBeInTheDocument();
    expect(screen.queryByText('Clinique du Parc')).not.toBeInTheDocument();
    expect(calls('etablissement_update')).toHaveLength(0);
  });

  it('Etablissement_blurFormattingOnly_notDirty', async () => {
    const user = await rendre();
    await user.click(modifier('Coordonnées'));
    const tel = screen.getByLabelText('Téléphone');
    await user.clear(tel);
    await user.type(tel, '0472123456');
    await user.tab();
    expect(tel).toHaveValue('04 72 12 34 56');
    await user.click(modifier('Adresse'));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.getByLabelText('Code postal')).toBeInTheDocument();
  });

  it('Etablissement_delaisConfigLoadedAfterOpening_formFollowsStoredValues', async () => {
    let charger: (v: unknown) => void = () => {};
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'etablissement_get': return etab;
        case 'document_list_for_entity': return [];
        case 'habilitation_config_get': return new Promise(r => { charger = r; });
        default: return undefined;
      }
    });
    const user = await rendre();
    await user.click(modifier('Rappels des appareils'));
    expect(screen.getByLabelText(/Contrôle qualité \(mois\)/)).toHaveValue('2');
    charger([{ item_type: 'controle_qualite', delai_alerte_mois: 3 }]);
    await waitFor(() => expect(screen.getByLabelText(/Contrôle qualité \(mois\)/)).toHaveValue('3'));
    expect(screen.getByLabelText(/Contrôle qualité \(mois\)/)).toBeEnabled();
  });

  it('Etablissement_delaisAndEtabSections_oneAtATime', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'etablissement_get': return etab;
        case 'document_list_for_entity': return [];
        case 'habilitation_config_get': return [{ item_type: 'controle_qualite', delai_alerte_mois: 2 }];
        default: return undefined;
      }
    });
    const user = await rendre();
    await user.click(modifier('Rappels des appareils'));
    expect(screen.getByLabelText(/Contrôle qualité \(mois\)/)).toBeEnabled();
    await user.click(modifier('Adresse'));
    expect(screen.getByLabelText(/Contrôle qualité \(mois\)/)).toBeDisabled();
    expect(screen.getByLabelText('Code postal')).toBeInTheDocument();

    // Rappels modifiés : garde avant d'ouvrir une autre section.
    await user.click(screen.getByRole('button', { name: 'Annuler' }));
    await user.click(modifier('Rappels des appareils'));
    const cq = screen.getByLabelText(/Contrôle qualité \(mois\)/);
    await user.clear(cq);
    await user.type(cq, '3');
    await user.click(modifier('Adresse'));
    expect(within(screen.getByRole('region', { name: 'Rappels des appareils' })).getByRole('alert'))
      .toHaveTextContent('Les modifications de « Rappels des appareils » ne sont pas enregistrées.');
    await user.click(screen.getByRole('button', { name: 'Abandonner et modifier « Adresse »' }));
    expect(screen.getByLabelText(/Contrôle qualité \(mois\)/)).toHaveValue('2');
    expect(screen.getByLabelText(/Contrôle qualité \(mois\)/)).toBeDisabled();
  });

  it('Etablissement_pdfRowUsableWhileAnotherSectionEdits', async () => {
    const user = await rendre();
    await user.click(modifier('Identification'));
    await user.click(screen.getByRole('button', { name: 'Charger le PDF — inventaire IRSN' }));
    await waitFor(() => expect(calls('document_pick_and_upload').length + calls('document_upload').length).toBeGreaterThan(0));
    // La section ouverte reste en édition.
    expect(screen.getByLabelText(/Dénomination/)).toBeInTheDocument();
  });

  it('Etablissement_backendError_shownInSectionAndInputKept', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'etablissement_get': return etab;
        case 'document_list_for_entity': return [];
        case 'etablissement_update': throw 'database is locked';
        default: return undefined;
      }
    });
    const user = await rendre();
    await user.click(modifier('Adresse'));
    const ville = screen.getByLabelText('Ville');
    await user.clear(ville);
    await user.type(ville, 'Lyon{Enter}');
    const adresse = screen.getByRole('region', { name: 'Adresse' });
    expect(await within(adresse).findByText(/Impossible d'enregistrer l'établissement/)).toBeInTheDocument();
    expect(ville).toHaveValue('Lyon');
  });

  it('Etablissement_invalidOwnAndElsewhere_focusGoesToFirstErrorOfPage', async () => {
    // Date d'envoi IRSN invalide (section ouverte) + SIRET invalide ailleurs : le focus va
    // au premier champ en erreur dans l'ordre de la page (la section ouverte, pas le bloc).
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'etablissement_get': return { ...etab, siret: '123' };
        case 'document_list_for_entity': return [];
        default: return undefined;
      }
    });
    const user = await rendre();
    await user.click(modifier('Inventaire IRSN'));
    const irsn = screen.getByRole('region', { name: 'Inventaire IRSN' });
    const envoi = within(irsn).getByLabelText("Date d'envoi");
    await user.clear(envoi);
    await user.type(envoi, '2024-13-45');
    await user.click(within(irsn).getByRole('button', { name: /Enregistrer/ }));
    expect(await within(irsn).findByText(/Certains champs sont à corriger/)).toBeInTheDocument();
    expect(within(irsn).getByLabelText('Numéro SIRET (section « Identification »)')).toBeInvalid();
    expect(document.activeElement).toBe(envoi);
    expect(calls('etablissement_update')).toHaveLength(0);
  });

  it('Etablissement_errorBanner_disappearsWhenAllErrorsFixed', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => {
      switch (cmd) {
        case 'etablissement_get': return { ...etab, siret: '123' };
        case 'document_list_for_entity': return [];
        default: return undefined;
      }
    });
    const user = await rendre();
    await user.click(modifier('Coordonnées'));
    const coord = screen.getByRole('region', { name: 'Coordonnées' });
    await user.click(within(coord).getByRole('button', { name: /Enregistrer/ }));
    expect(await within(coord).findByText(/Certains champs sont à corriger/)).toBeInTheDocument();
    const siret = within(coord).getByLabelText('Numéro SIRET (section « Identification »)');
    await user.clear(siret);
    await user.type(siret, '73282932000074');
    await waitFor(() => expect(within(coord).queryByText(/Certains champs sont à corriger/)).not.toBeInTheDocument());
  });
});
