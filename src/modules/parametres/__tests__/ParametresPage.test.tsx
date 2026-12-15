import { describe, it, expect, vi, beforeEach } from 'vitest';
import { toast } from 'sonner';
import userEvent from '@testing-library/user-event';
import { renderWithProviders, screen, waitFor, fireEvent } from '../../../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import ParametresPage, { texteDerniereSauvegarde, texteModifications } from '../ParametresPage';
import type { EtatSauvegarde, MethodesConnexion } from '../../../lib/api';

vi.mock('sonner', () => ({ toast: { success: vi.fn(), warning: vi.fn(), error: vi.fn() }, Toaster: () => null }));
beforeEach(() => { vi.mocked(toast.success).mockClear(); });

const SAUVEGARDE_RECENTE: EtatSauvegarde = { derniere_sauvegarde: '2026-12-10', jours: 5, modifications: 3, rappel: false };

const preparer = (methodes: Partial<MethodesConnexion>, sauvegarde: EtatSauvegarde = SAUVEGARDE_RECENTE) => {
  vi.mocked(invoke).mockImplementation(async (cmd) => {
    if (cmd === 'methodes_connexion') return { hello: false, totp: false, hello_disponible: true, tpm_disponible: true, ...methodes };
    if (cmd === 'sauvegarde_etat') return sauvegarde;
    if (cmd === 'captures_ecran_etat') return true;
    if (cmd === 'session_check') return { authenticated: true };
    return undefined;
  });
};
const appels = (nom: string) => vi.mocked(invoke).mock.calls.filter(([cmd]) => cmd === nom);

describe('texteDerniereSauvegarde', () => {
  it('texteDerniereSauvegarde_aucune_afficheAucune', () => {
    expect(texteDerniereSauvegarde({ derniere_sauvegarde: null, jours: null, modifications: 0, rappel: true }))
      .toBe('Dernière sauvegarde : aucune');
  });
  it('texteDerniereSauvegarde_aujourdhui_afficheAujourdhui', () => {
    expect(texteDerniereSauvegarde({ ...SAUVEGARDE_RECENTE, jours: 0 }))
      .toBe("Dernière sauvegarde : aujourd'hui (10/12/2026)");
  });
  it('texteDerniereSauvegarde_unJour_singulier', () => {
    expect(texteDerniereSauvegarde({ ...SAUVEGARDE_RECENTE, jours: 1 }))
      .toBe('Dernière sauvegarde : il y a 1 jour (10/12/2026)');
  });
  it('texteDerniereSauvegarde_plusieursJours_pluriel', () => {
    expect(texteDerniereSauvegarde(SAUVEGARDE_RECENTE))
      .toBe('Dernière sauvegarde : il y a 5 jours (10/12/2026)');
  });
});

describe('texteModifications', () => {
  it('texteModifications_compteur_singulierPlurielEtAucune', () => {
    expect(texteModifications(0)).toBe('Aucune modification depuis la dernière sauvegarde.');
    expect(texteModifications(1)).toBe('1 modification depuis la dernière sauvegarde.');
    expect(texteModifications(47)).toBe('47 modifications depuis la dernière sauvegarde.');
  });
  it('texteDerniereSauvegarde_dateFuture_signaleHorloge', () => {
    expect(texteDerniereSauvegarde({ ...SAUVEGARDE_RECENTE, jours: -3 }))
      .toBe("Dernière sauvegarde : le 10/12/2026 (postérieure à la date de ce poste : vérifiez l'horloge)");
  });
});

describe('ParametresPage', () => {
  it('ParametresPage_fichierTotpIllisible_signaleEtProposeDeReconfigurer', async () => {
    preparer({ hello: true, totp: true, totp_illisible: true });
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    expect(await screen.findByText('Inutilisable : fichier du code TOTP illisible. Reconfigurez le code TOTP.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Reconfigurer le code TOTP' })).toBeInTheDocument();
  });

  it('ParametresPage_fichierTotpLisible_afficheActive', async () => {
    preparer({ hello: true, totp: true, totp_illisible: false });
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    expect(await screen.findByRole('button', { name: 'Reconfigurer le code TOTP' })).toBeInTheDocument();
    expect(screen.queryByText(/fichier du code TOTP illisible/)).not.toBeInTheDocument();
  });

  it('ParametresPage_confirmation_focusInitialEchapAnnuleEtFocusRevient', async () => {
    preparer({ hello: true, totp: true });
    const user = userEvent.setup();
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    const declencheur = await screen.findByRole('button', { name: 'Retirer le code TOTP' });
    declencheur.focus();
    await user.click(declencheur);
    expect(screen.getByRole('button', { name: 'Confirmer avec Windows Hello' })).toHaveFocus();
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(declencheur).toHaveFocus();
  });

  it('ParametresPage_confirmation_tabResteDansLaFenetre', async () => {
    preparer({ hello: true, totp: true });
    const user = userEvent.setup();
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    await user.click(await screen.findByRole('button', { name: 'Retirer le code TOTP' }));
    const dialog = screen.getByRole('dialog');
    for (let i = 0; i < 6; i++) {
      await user.tab();
      expect(dialog.contains(document.activeElement)).toBe(true);
    }
    await user.tab({ shift: true });
    expect(dialog.contains(document.activeElement)).toBe(true);
  });

  it('ParametresPage_codeFaux_refocusLeChampDuCode', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'methodes_connexion') return { hello: false, totp: true, hello_disponible: true, tpm_disponible: true };
      if (cmd === 'sauvegarde_etat') return SAUVEGARDE_RECENTE;
      if (cmd === 'captures_ecran_etat') return true;
      if (cmd === 'connexion_confirmer') throw 'Code TOTP invalide';
      return undefined;
    });
    const user = userEvent.setup();
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    await user.click(await screen.findByRole('button', { name: 'Reconfigurer le code TOTP' }));
    const champ = screen.getByLabelText('Code TOTP à 6 chiffres');
    expect(champ).toHaveFocus();
    fireEvent.change(champ, { target: { value: '123456' } });
    await screen.findByRole('alert');
    await waitFor(() => expect(screen.getByLabelText('Code TOTP à 6 chiffres')).toHaveFocus());
  });

  it('ParametresPage_sauvegarde_afficheCompteurEtLienTableauDeBord', async () => {
    preparer({ hello: true }, { derniere_sauvegarde: '2026-12-10', jours: 3, modifications: 52, rappel: true });
    const user = userEvent.setup();
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    expect(await screen.findByText('52 modifications depuis la dernière sauvegarde.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Aller au tableau de bord' }));
  });

  it('ParametresPage_seuleMethodeHello_retirerDesactive', async () => {
    preparer({ hello: true });
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    expect(await screen.findByRole('button', { name: 'Retirer Windows Hello' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Retirer Windows Hello' })).toHaveAccessibleDescription(/La dernière méthode active ne peut pas être retirée/);
    expect(screen.getByText(/La dernière méthode active ne peut pas être retirée/)).toBeInTheDocument();
  });

  it('ParametresPage_retirerTotp_confirmeParHelloPuisRetire', async () => {
    preparer({ hello: true, totp: true });
    const user = userEvent.setup();
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    await user.click(await screen.findByRole('button', { name: 'Retirer le code TOTP' }));
    await user.click(screen.getByRole('button', { name: 'Confirmer avec Windows Hello' }));
    await waitFor(() => expect(appels('totp_revoke')).toHaveLength(1));
    expect(appels('connexion_confirmer')[0][1]).toEqual({ methode: 'hello', code: null });
  });

  it('ParametresPage_confirmationTotpRefusee_afficheErreurSansRetirer', async () => {
    preparer({ hello: true, totp: true });
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      if (cmd === 'methodes_connexion') return { hello: true, totp: true, hello_disponible: true, tpm_disponible: true };
      if (cmd === 'sauvegarde_etat') return SAUVEGARDE_RECENTE;
      if (cmd === 'captures_ecran_etat') return true;
      if (cmd === 'connexion_confirmer') throw 'Code TOTP invalide';
      return undefined;
    });
    const user = userEvent.setup();
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    await user.click(await screen.findByRole('button', { name: 'Retirer Windows Hello' }));
    fireEvent.change(screen.getByLabelText('Code TOTP à 6 chiffres'), { target: { value: '123456' } });
    expect(await screen.findByRole('alert')).toHaveTextContent(/Code incorrect ou expiré/);
    expect(appels('hello_retirer')).toHaveLength(0);
  });

  it('ParametresPage_ajouterHelloDepuisTotp_confirmeParCodePuisActive', async () => {
    preparer({ totp: true });
    const user = userEvent.setup();
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    await user.click(await screen.findByRole('button', { name: 'Activer Windows Hello' }));
    fireEvent.change(screen.getByLabelText('Code TOTP à 6 chiffres'), { target: { value: '654321' } });
    await waitFor(() => expect(appels('hello_activer')).toHaveLength(1));
    expect(appels('connexion_confirmer')[0][1]).toEqual({ methode: 'totp', code: '654321' });
  });

  it('ParametresPage_rappelNecessaire_afficheAvertissement', async () => {
    preparer({ hello: true }, { derniere_sauvegarde: null, jours: null, modifications: 0, rappel: true });
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    expect(await screen.findByText('Dernière sauvegarde : aucune')).toBeInTheDocument();
    expect(screen.getByRole('status')).toHaveTextContent(/Pensez à faire une sauvegarde chiffrée/);
  });

  it('ParametresPage_sauvegardeRecente_sansAvertissement', async () => {
    preparer({ hello: true });
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    expect(await screen.findByText(/il y a 5 jours/)).toBeInTheDocument();
    expect(screen.queryByRole('status')).not.toBeInTheDocument();
  });
});

describe('ParametresPage — captures d\'écran (lot W5)', () => {
  const CASE = /Masquer PCR Manager dans les captures/;
  const preparerCaptures = (etat: () => Promise<boolean>, definir?: (exclure: boolean) => Promise<boolean>) => {
    vi.mocked(invoke).mockImplementation(async (cmd, args) => {
      if (cmd === 'methodes_connexion') return { hello: true, totp: false, hello_disponible: true, tpm_disponible: true };
      if (cmd === 'sauvegarde_etat') return SAUVEGARDE_RECENTE;
      if (cmd === 'captures_ecran_etat') return etat();
      if (cmd === 'captures_ecran_definir' && definir) return definir((args as { exclure: boolean }).exclure);
      return undefined;
    });
  };

  it('CapturesEcran_etatExclu_caseCocheeSansAvertissement', async () => {
    preparerCaptures(async () => true);
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    expect(await screen.findByRole('checkbox', { name: CASE })).toBeChecked();
    expect(screen.queryByText(/montrent les données affichées/)).not.toBeInTheDocument();
  });

  it('CapturesEcran_etatAutorise_caseDecocheeAvecAvertissement', async () => {
    preparerCaptures(async () => false);
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    expect(await screen.findByRole('checkbox', { name: CASE })).not.toBeChecked();
    expect(screen.getByText(/montrent les données affichées/)).toBeInTheDocument();
  });

  it('CapturesEcran_decocher_appelleDefinirFalseEtAfficheAvertissement', async () => {
    preparerCaptures(async () => true, async (exclure) => exclure);
    const user = userEvent.setup();
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    await user.click(await screen.findByRole('checkbox', { name: CASE }));
    await waitFor(() => expect(appels('captures_ecran_definir')).toHaveLength(1));
    expect(appels('captures_ecran_definir')[0][1]).toEqual({ exclure: false });
    expect(await screen.findByText(/montrent les données affichées/)).toBeInTheDocument();
    expect(screen.getByRole('checkbox', { name: CASE })).not.toBeChecked();
  });

  it('CapturesEcran_echecDefinir_afficheErreurEtGardeEtat', async () => {
    preparerCaptures(async () => true, async () => { throw "Le réglage des captures d'écran n'a pas pu être appliqué à la fenêtre."; });
    const user = userEvent.setup();
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    await user.click(await screen.findByRole('checkbox', { name: CASE }));
    expect(await screen.findByRole('alert')).toHaveTextContent("Le réglage des captures d'écran n'a pas pu être appliqué à la fenêtre.");
    await waitFor(() => expect(screen.getByRole('checkbox', { name: CASE })).toBeChecked());
  });

  it('CapturesEcran_lectureEchoue_afficheErreurSansCase', async () => {
    preparerCaptures(async () => { throw 'erreur'; });
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    expect(await screen.findByText("Impossible de lire le réglage des captures d'écran.")).toBeInTheDocument();
    expect(screen.queryByRole('checkbox', { name: CASE })).not.toBeInTheDocument();
  });

  it('CapturesEcran_lectureEnCours_afficheChargement', async () => {
    preparerCaptures(() => new Promise<boolean>(() => {}));
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    expect(await screen.findByText('Chargement du réglage…')).toBeInTheDocument();
    expect(screen.queryByRole('checkbox', { name: CASE })).not.toBeInTheDocument();
  });

  it('CapturesEcran_lectureEchoue_reessayerRelitEtAfficheLaCase', async () => {
    let n = 0;
    preparerCaptures(async () => { if (++n <= 1) throw 'erreur'; return true; });
    const user = userEvent.setup();
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    await user.click(await screen.findByRole('button', { name: 'Réessayer' }));
    expect(await screen.findByRole('checkbox', { name: CASE })).toBeChecked();
    expect(screen.queryByText("Impossible de lire le réglage des captures d'écran.")).not.toBeInTheDocument();
  });

  it('CapturesEcran_pendantEcriture_caseResteActiveEtGardeLeFocus', async () => {
    let fin: (v: boolean) => void = () => {};
    preparerCaptures(async () => true, () => new Promise<boolean>(r => { fin = r; }));
    const user = userEvent.setup();
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    const case_ = await screen.findByRole('checkbox', { name: CASE });
    case_.focus();
    await user.keyboard(' ');
    await waitFor(() => expect(appels('captures_ecran_definir')).toHaveLength(1));
    expect(case_).not.toBeDisabled();
    expect(case_).toHaveFocus();
    await user.keyboard(' ');
    expect(appels('captures_ecran_definir')).toHaveLength(1);
    fin(false);
    expect(await screen.findByText(/montrent les données affichées/)).toBeInTheDocument();
    expect(case_).toHaveFocus();
  });

  it('CapturesEcran_decocher_aucunToastDeSucces_lAvertissementSuffit', async () => {
    preparerCaptures(async () => true, async (exclure) => exclure);
    const user = userEvent.setup();
    renderWithProviders(<ParametresPage />, { route: '/parametres' });
    await user.click(await screen.findByRole('checkbox', { name: CASE }));
    expect(await screen.findByText(/montrent les données affichées/)).toBeInTheDocument();
    expect(toast.success).not.toHaveBeenCalled();
  });
});
