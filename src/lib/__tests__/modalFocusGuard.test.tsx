import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { renderWithProviders, screen, within } from '../../test/test-utils';
import { installerGardeFocusModale, modaleOuverte } from '../modalFocusGuard';
import TravailleursList from '../../modules/travailleurs/TravailleursList';
import ReinitialisationApplication from '../../modules/auth/ReinitialisationApplication';

// Revue UI/UX cycle 1 (hors lot), corrigé au cycle data-integrity 1 : Tab hors de la fenêtre
// « Ajouter un travailleur » atteignait les liens de la barre latérale derrière le fond.

let retirer: () => void;
beforeEach(() => { retirer = installerGardeFocusModale(); });
afterEach(() => { retirer(); document.body.innerHTML = ''; });

function page(): { lien: HTMLAnchorElement; premier: HTMLInputElement; dernier: HTMLButtonElement; panneau: HTMLDivElement } {
  document.body.innerHTML = `
    <nav><a href="/travailleurs" id="lien">Travailleurs</a></nav>
    <div tabindex="0" id="panneau">
      <div role="dialog" aria-modal="true" aria-label="Fenêtre">
        <input id="premier" />
        <input id="milieu" />
        <button type="button" disabled>Inactif</button>
        <button type="submit" id="dernier">Enregistrer</button>
      </div>
    </div>`;
  return {
    lien: document.getElementById('lien') as HTMLAnchorElement,
    premier: document.getElementById('premier') as HTMLInputElement,
    dernier: document.getElementById('dernier') as HTMLButtonElement,
    panneau: document.getElementById('panneau') as HTMLDivElement,
  };
}

const tab = (shiftKey = false) => {
  const e = new KeyboardEvent('keydown', { key: 'Tab', shiftKey, bubbles: true, cancelable: true });
  (document.activeElement ?? document.body).dispatchEvent(e);
  return e;
};

describe('installerGardeFocusModale', () => {
  it('tabDepuisLeDernier_revientAuPremier', () => {
    const { premier, dernier } = page();
    dernier.focus();
    expect(tab().defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(premier);
  });

  it('majTabDepuisLePremier_vaAuDernier', () => {
    const { premier, dernier } = page();
    premier.focus();
    expect(tab(true).defaultPrevented).toBe(true);
    expect(document.activeElement).toBe(dernier);
  });

  // Revue sécurité cycle 1 (hors lot) : la garde, installée au démarrage, passait AVANT les pièges
  // posés ensuite sur le document (useFocusTrap, fenêtre de réinitialisation) et déplaçait le focus
  // une seconde fois. Elle écoute désormais la fenêtre et laisse faire un piège qui a déjà agi.
  it('piegeDuDocumentDejaApplique_laGardeNeDeplacePasLeFocusUneSecondeFois', () => {
    const { premier, dernier } = page();
    const milieu = document.getElementById('milieu') as HTMLInputElement;
    const piege = (e: KeyboardEvent) => {
      if (e.key === 'Tab' && document.activeElement === dernier) {
        e.preventDefault();
        milieu.focus();
      }
    };
    document.addEventListener('keydown', piege);
    try {
      dernier.focus();
      expect(tab().defaultPrevented).toBe(true);
      expect(document.activeElement).toBe(milieu);
      expect(document.activeElement).not.toBe(premier);
    } finally {
      document.removeEventListener('keydown', piege);
    }
  });

  it('retirer_neLaissePlusAucunEcouteur', () => {
    const { dernier } = page();
    retirer();
    dernier.focus();
    expect(tab().defaultPrevented).toBe(false);
    expect(document.activeElement).toBe(dernier);
    retirer = installerGardeFocusModale();
  });

  it('fenetreDeReinitialisation_TabResteDedansEtEffacerResteExige', async () => {
    vi.mocked(invoke).mockResolvedValue(undefined);
    const onTerminee = vi.fn();
    const { unmount } = renderWithProviders(<ReinitialisationApplication onTerminee={onTerminee} />);
    await userEvent.click(screen.getByRole('button', { name: "Code perdu ? Réinitialiser l'application" }));
    const dialogue = screen.getByRole('alertdialog');
    const champ = within(dialogue).getByRole('textbox');
    const annuler = within(dialogue).getByRole('button', { name: 'Annuler' });
    const effacer = within(dialogue).getByRole('button', { name: 'Tout effacer définitivement' });
    // Sans le mot, le bouton reste inactif : la garde ne le rend jamais atteignable ni actif.
    expect(effacer).toBeDisabled();
    annuler.focus();
    await userEvent.tab();
    expect(dialogue.contains(document.activeElement)).toBe(true);
    await userEvent.click(champ);
    await userEvent.type(champ, 'EFFACER');
    expect(champ).toHaveValue('EFFACER');
    expect(effacer).toBeEnabled();
    await userEvent.tab();
    await userEvent.tab();
    await userEvent.tab();
    expect(dialogue.contains(document.activeElement)).toBe(true);
    await userEvent.click(effacer);
    expect(invoke).toHaveBeenCalledWith('reinitialiser_application', { confirmation: 'EFFACER' });
    unmount();
  });

  it('tabAuMilieu_laisseLeNavigateurAvancer', () => {
    const { premier } = page();
    premier.focus();
    expect(tab().defaultPrevented).toBe(false);
  });

  it('focusHorsDeLaFenetre_tabLeRameneAuPremier', () => {
    const { lien, premier } = page();
    lien.focus();
    tab();
    expect(document.activeElement).toBe(premier);
  });

  // Safari : Tab ne s'arrête pas sur les boutons, le dernier champ atteint n'est pas le dernier
  // élément de la liste ; le focus qui sort quand même est ramené.
  it('focusSortiParTab_estRamene', () => {
    const { lien, premier, dernier } = page();
    document.getElementById('milieu')!.focus();
    tab();
    lien.focus(); // action par défaut de Tab dans Safari (bouton sauté)
    expect(document.activeElement).toBe(premier);
    tab(true);
    lien.focus();
    expect(document.activeElement).toBe(dernier);
  });

  // Safari donne le focus d'une pression de souris au premier ancêtre focalisable (panneau
  // d'onglet) : ce focus-là n'est jamais déplacé (le calendrier des champs date en dépend).
  it('focusDonneParLaSourisAUnAncetre_nestPasDeplace', () => {
    const { panneau } = page();
    panneau.focus();
    expect(document.activeElement).toBe(panneau);
  });

  it('piegeDejaGereParLaFenetre_rienDePlus', () => {
    const { premier, dernier } = page();
    dernier.focus();
    const e = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true });
    e.preventDefault();
    dernier.dispatchEvent(e);
    expect(document.activeElement).not.toBe(premier);
  });

  it('aucuneFenetre_tabLibre', () => {
    document.body.innerHTML = '<a href="/" id="a">A</a><div role="dialog" aria-modal="false"><button>Jour</button></div>';
    expect(modaleOuverte()).toBeNull();
    document.getElementById('a')!.focus();
    expect(tab().defaultPrevented).toBe(false);
  });

  it('fenetresSuperposees_laDerniereGardeLeFocus', () => {
    document.body.innerHTML = `
      <div role="dialog" aria-modal="true"><input id="dessous" /></div>
      <div role="dialog" aria-modal="true"><input id="dessus1" /><input id="dessus2" /></div>`;
    document.getElementById('dessus2')!.focus();
    tab();
    expect(document.activeElement).toBe(document.getElementById('dessus1'));
  });
});

describe('Fenêtre « Ajouter un travailleur » — Tab reste dans la fenêtre', () => {
  beforeEach(() => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) => (cmd === 'travailleur_list' ? [] : null));
  });

  it('tabsSuccessifs_neQuittentJamaisLaFenetre', async () => {
    const user = userEvent.setup();
    renderWithProviders(<><a href="/sidebar">Barre latérale</a><TravailleursList /></>, { route: '/travailleurs' });
    await user.click(screen.getByRole('button', { name: /Ajouter un travailleur/i }));
    const fenetre = screen.getByRole('dialog', { name: 'Ajouter un travailleur' });
    const nombre = within(fenetre).getAllByRole('textbox').length + within(fenetre).getAllByRole('button').length;

    for (let i = 0; i < nombre + 3; i++) {
      await user.tab();
      expect(fenetre.contains(document.activeElement)).toBe(true);
    }
    for (let i = 0; i < nombre + 3; i++) {
      await user.tab({ shift: true });
      expect(fenetre.contains(document.activeElement)).toBe(true);
    }
  });
});
