import { describe, it, expect, vi, beforeEach } from 'vitest';
import userEvent from '@testing-library/user-event';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import ReinitialisationApplication from '../ReinitialisationApplication';
import LoginPage from '../LoginPage';
import { confirmationValide, estDossierMac, estReinitialisationInachevee } from '../reinitialisation';

const mockInvoke = vi.mocked(invoke);

function ouvrir() {
  return userEvent.click(screen.getByRole('button', { name: "Code perdu ? Réinitialiser l'application" }));
}

describe('estDossierMac', () => {
  it('reconnaît le message du backend (MESSAGE_DOSSIER_MAC) et lui seul', () => {
    expect(estDossierMac("Ce dossier de données vient de l'ancienne version macOS de PCR Manager : …")).toBe(true);
    expect(estDossierMac("Accès au Gestionnaire d'identifiants Windows refusé.")).toBe(false);
    expect(estDossierMac('')).toBe(false);
  });

  it('reconnaît aussi la base sans clé sur ce PC (MESSAGE_BASE_SANS_CLE)', () => {
    expect(estDossierMac("Le dossier de données contient une base PCR Manager dont la clé n'est pas enregistrée sur ce PC : …")).toBe(true);
  });

  it("reconnaît aussi la base d'un premier lancement interrompu (MESSAGE_PREMIER_LANCEMENT_INTERROMPU)", () => {
    expect(
      estDossierMac(
        'Le premier lancement de PCR Manager sur ce PC a sans doute été interrompu avant le choix de la méthode de connexion : …',
      ),
    ).toBe(true);
  });
});

describe('estReinitialisationInachevee', () => {
  it('reconnaît le message du backend (MESSAGE_INACHEVEE) et lui seul', () => {
    expect(estReinitialisationInachevee("Une réinitialisation de PCR Manager a été commencée mais n'est pas terminée : …")).toBe(true);
    expect(estReinitialisationInachevee("Accès au Gestionnaire d'identifiants Windows refusé.")).toBe(false);
    expect(estReinitialisationInachevee('')).toBe(false);
  });

  it("ne confond pas un dossier de données inaccessible avec une réinitialisation commencée (MESSAGE_ETAT_INVERIFIABLE)", () => {
    expect(
      estReinitialisationInachevee(
        "Le dossier de données de PCR Manager n'est pas accessible pour le moment : l'application ne peut pas vérifier son état et n'ouvre aucune base. Rien n'a été effacé. Cliquez « Réessayer » ou relancez PCR Manager.",
      ),
    ).toBe(false);
  });
});

describe('confirmationValide', () => {
  it('exige exactement EFFACER (espaces autour tolérés)', () => {
    expect(confirmationValide('EFFACER')).toBe(true);
    expect(confirmationValide(' EFFACER ')).toBe(true);
    expect(confirmationValide('effacer')).toBe(false);
    expect(confirmationValide('EFFACE')).toBe(false);
    expect(confirmationValide('')).toBe(false);
    expect(confirmationValide('\tEFFACER\n')).toBe(true);
    expect(confirmationValide('\uFEFFEFFACER'), 'même règle que Rust (str::trim_matches)').toBe(false);
  });
});

describe('ReinitialisationApplication', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockInvoke.mockResolvedValue(undefined);
  });

  it("explique que tout est effacé définitivement et n'active le bouton qu'avec EFFACER", async () => {
    renderWithProviders(<ReinitialisationApplication onTerminee={vi.fn()} />);
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
    await ouvrir();

    const dialog = screen.getByRole('alertdialog');
    expect(dialog).toHaveTextContent(/effacées définitivement/);
    expect(dialog).toHaveTextContent(/suivi médical/);
    expect(dialog).toHaveTextContent(/dosimétrie/);
    expect(dialog).toHaveTextContent(/documents joints/);
    expect(dialog).toHaveTextContent(/irréversible/);
    expect(dialog).toHaveTextContent(/sauvegarde chiffrée/);

    const champ = screen.getByLabelText(/Pour confirmer, saisissez/);
    expect(document.activeElement).toBe(champ);
    const bouton = screen.getByRole('button', { name: 'Tout effacer définitivement' });
    expect(bouton).toBeDisabled();
    await userEvent.type(champ, 'effacer');
    expect(bouton).toBeDisabled();
    await userEvent.keyboard('{Enter}');
    expect(mockInvoke).not.toHaveBeenCalledWith('reinitialiser_application', expect.anything());
    await userEvent.clear(champ);
    await userEvent.type(champ, 'EFFACER');
    expect(bouton).toBeEnabled();
  });

  it('envoie le mot au backend puis termine (rechargement)', async () => {
    const onTerminee = vi.fn();
    renderWithProviders(<ReinitialisationApplication onTerminee={onTerminee} />);
    await ouvrir();
    await userEvent.type(screen.getByLabelText(/Pour confirmer, saisissez/), 'EFFACER');
    await userEvent.click(screen.getByRole('button', { name: 'Tout effacer définitivement' }));

    await waitFor(() => expect(onTerminee).toHaveBeenCalledTimes(1));
    expect(mockInvoke).toHaveBeenCalledWith('reinitialiser_application', { confirmation: 'EFFACER' });
  });

  it("affiche l'erreur du backend et ne termine pas (réinitialisation à relancer)", async () => {
    const msg = 'La réinitialisation n\'est pas terminée. Non effacé : éléments « PCRManager » du Gestionnaire d\'identifiants Windows.';
    mockInvoke.mockRejectedValue(msg);
    const onTerminee = vi.fn();
    renderWithProviders(<ReinitialisationApplication onTerminee={onTerminee} />);
    await ouvrir();
    await userEvent.type(screen.getByLabelText(/Pour confirmer, saisissez/), 'EFFACER');
    await userEvent.click(screen.getByRole('button', { name: 'Tout effacer définitivement' }));

    expect(await screen.findByRole('alert')).toHaveTextContent(/n'est pas terminée/);
    expect(onTerminee).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Tout effacer définitivement' })).toBeEnabled();
  });

  it('Annuler et Échap ferment sans rien effacer', async () => {
    renderWithProviders(<ReinitialisationApplication onTerminee={vi.fn()} />);
    await ouvrir();
    await userEvent.type(screen.getByLabelText(/Pour confirmer, saisissez/), 'EFFACER');
    await userEvent.click(screen.getByRole('button', { name: 'Annuler' }));
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();

    await ouvrir();
    expect(screen.getByLabelText(/Pour confirmer, saisissez/)).toHaveValue('');
    await userEvent.keyboard('{Escape}');
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
    expect(mockInvoke).not.toHaveBeenCalledWith('reinitialiser_application', expect.anything());
  });
});

describe('ReinitialisationApplication — retours utilisateur', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockInvoke.mockResolvedValue(undefined);
  });

  it('explique pourquoi le bouton reste inactif quand la casse est mauvaise', async () => {
    renderWithProviders(<ReinitialisationApplication onTerminee={vi.fn()} />);
    await ouvrir();
    expect(screen.queryByText(/Saisissez exactement/)).not.toBeInTheDocument();
    await userEvent.type(screen.getByLabelText(/Pour confirmer, saisissez/), 'effacer');
    expect(screen.getByText(/Saisissez exactement EFFACER, en majuscules./)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Tout effacer définitivement' })).toBeDisabled();
  });

  it("indique l'effacement en cours, sans aide propre à macOS", async () => {
    mockInvoke.mockReturnValue(new Promise(() => {}));
    renderWithProviders(<ReinitialisationApplication onTerminee={vi.fn()} />);
    await ouvrir();
    await userEvent.type(screen.getByLabelText(/Pour confirmer, saisissez/), 'EFFACER');
    await userEvent.click(screen.getByRole('button', { name: 'Tout effacer définitivement' }));
    const statut = await screen.findByRole('status');
    expect(statut).toHaveTextContent(/Effacement en cours/);
    expect(statut).not.toHaveTextContent(/trousseau|macOS|Cmd\+Tab/);
  });

  it("redonne le focus au champ après un échec et masque le reste de la page", async () => {
    mockInvoke.mockRejectedValue("Non effacé : Gestionnaire d'identifiants Windows.");
    const racine = document.createElement('div');
    racine.id = 'root';
    document.body.appendChild(racine);
    try {
      renderWithProviders(<ReinitialisationApplication onTerminee={vi.fn()} />, { container: racine });
      await ouvrir();
      expect(racine).toHaveAttribute('aria-hidden', 'true');
      const champ = screen.getByLabelText(/Pour confirmer, saisissez/);
      await userEvent.type(champ, 'EFFACER');
      await userEvent.click(screen.getByRole('button', { name: 'Tout effacer définitivement' }));
      await screen.findByRole('alert');
      await waitFor(() => expect(document.activeElement).toBe(champ));
      await userEvent.keyboard('{Escape}');
      expect(racine).not.toHaveAttribute('aria-hidden');
    } finally {
      racine.remove();
    }
  });

  it('la fenêtre est montée sur le body (couvre toute la fenêtre)', async () => {
    renderWithProviders(<ReinitialisationApplication onTerminee={vi.fn()} />);
    await ouvrir();
    expect(screen.getByRole('alertdialog').parentElement?.parentElement).toBe(document.body);
  });
});

describe('ReinitialisationApplication — fenêtre modale', () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mockInvoke.mockResolvedValue(undefined);
  });

  it("Tab reste dans la fenêtre et Échap la ferme même si le focus est ailleurs", async () => {
    renderWithProviders(
      <>
        <button type="button">Déverrouiller dessous</button>
        <ReinitialisationApplication onTerminee={vi.fn()} />
      </>,
    );
    await ouvrir();
    const champ = screen.getByLabelText(/Pour confirmer, saisissez/);
    await userEvent.type(champ, 'EFFACER');
    const effacer = screen.getByRole('button', { name: 'Tout effacer définitivement' });
    const annuler = screen.getByRole('button', { name: 'Annuler' });

    await userEvent.tab();
    expect(document.activeElement).toBe(annuler);
    await userEvent.tab();
    expect(document.activeElement).toBe(effacer);
    await userEvent.tab();
    expect(document.activeElement).toBe(champ);
    await userEvent.tab({ shift: true });
    expect(document.activeElement).toBe(effacer);

    screen.getByRole('button', { name: 'Déverrouiller dessous' }).focus();
    await userEvent.keyboard('{Escape}');
    expect(screen.queryByRole('alertdialog')).not.toBeInTheDocument();
  });
});

describe('LoginPage — réinitialisation dans tous les modes', () => {
  beforeEach(() => vi.clearAllMocks());

  it.each([
    ['Windows Hello', true, false],
    ['TOTP', false, true],
    ['Windows Hello et TOTP', true, true],
    ['première configuration', false, false],
  ])('mode %s : action « Code perdu ? » présente', async (_nom, hello, totp) => {
    mockInvoke.mockImplementation(async (cmd: string) => {
      if (cmd === 'methodes_connexion') return { hello, totp, hello_disponible: true, tpm_disponible: true };
      if (cmd === 'session_check') return { authenticated: false };
      return undefined;
    });
    renderWithProviders(<LoginPage />, { route: '/login' });
    expect(await screen.findByRole('button', { name: "Code perdu ? Réinitialiser l'application" })).toBeInTheDocument();
  });
});
