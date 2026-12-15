// Lot M (M1) : le calendrier des champs date ne fonctionnait pas dans les fenêtres du module
// appareils sur l'ancien WebKit (macOS Catalina). Cause : la fenêtre (ModalShell) était une boîte
// arrondie qui défilait (`max-h-[90vh] overflow-y-auto`) ; ce WebKit rogne alors les descendants
// `position: fixed` (le calendrier). Les fenêtres des fiches travailleur, où il fonctionne,
// défilent par leur fond plein écran. jsdom n'applique pas Tailwind : on vérifie les classes.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import type React from 'react';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { renderWithProviders, screen, within, waitFor, fireEvent } from '../../../test/test-utils';
import {
  AppareilFormModal, ControleExterneModal, ControleInterneRealisationModal, ModalShell, VerificationFormModal,
} from '../AppareilModals';
import { ArFaitModal } from '../ArFaitModal';
import { PanneModal, PreventiveModal } from '../MaintenanceModals';
import { VtGrilleModal } from '../VtGrilleModal';
import { isoToFr, todayIso } from '../../../lib/dates';
import type { ControleQualite } from '../../../types/domain';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

vi.mock('sonner', () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(invoke).mockImplementation(async () => []);
});

/** Classe qui fait d'un élément une boîte défilante ou rognante. */
const ROGNE = /(^|\s)(overflow(-[xy])?-(auto|hidden|scroll|clip)|max-h-)/;

/**
 * Boîtes qui défilent ou rognent parmi les ancêtres du calendrier : seul le fond plein écran
 * de la fenêtre (`fixed inset-0`) est admis ; sinon le WebKit de Catalina masque le calendrier.
 */
function ancetresRognants(calendrier: HTMLElement): string[] {
  const fautifs: string[] = [];
  let fond: HTMLElement | null = null;
  for (let el = calendrier.parentElement; el; el = el.parentElement) {
    if (el.hasAttribute('data-modal-fond')) {
      fond = el;
      expect(el.className).toMatch(/(^|\s)fixed(\s|$)/);
      expect(el.className).toMatch(/(^|\s)inset-0(\s|$)/);
      continue;
    }
    if (typeof el.className === 'string' && ROGNE.test(el.className)) fautifs.push(el.className);
  }
  expect(fond).not.toBeNull();
  return fautifs;
}

const premierDuMois = todayIso().slice(0, 8) + '01';

const controle = {
  id: 1, appareil_id: 1, type_: 'partiel_interne_3m', date_realisation: null, date_echeance: '2026-12-31',
  realise_par: null, observations: null, controle_externe_id: null,
} as unknown as ControleQualite;

const appareil = { id: 1, designation: 'Arceau', lieu_utilisation: 'Bloc' };

const cas: [string, () => React.ReactElement][] = [
  ['appareil (date de mise en service)', () => <AppareilFormModal onClose={() => {}} />],
  ['vérification technique', () => <VerificationFormModal appareilId={1} onClose={() => {}} />],
  ['contrôle qualité externe', () => <ControleExterneModal appareilId={1} onClose={() => {}} />],
  ['contrôle qualité interne', () => (
    <ControleInterneRealisationModal controle={controle} libelle="CQ interne" onClose={() => {}} />
  )],
  ['AR fait', () => <ArFaitModal itemId={1} depuis="2020-01-01" libelle="AR" onClose={() => {}} />],
  ['panne', () => <PanneModal appareilId={1} onClose={() => {}} />],
  ['maintenance préventive', () => <PreventiveModal appareilId={1} onClose={() => {}} />],
  ['VT interne (grille)', () => <VtGrilleModal appareil={appareil} onClose={() => {}} />],
];

describe('Lot M — calendrier des champs date dans les fenêtres appareils', () => {
  it.each(cas)('%s : chaque calendrier s’ouvre hors de toute boîte rognante et le jour choisi remplit le champ', async (_nom, rendu) => {
    const user = userEvent.setup();
    renderWithProviders(rendu());
    const dialogue = await screen.findByRole('dialog');
    const boutons = within(dialogue).getAllByRole('button', { name: 'Choisir dans le calendrier' });
    expect(boutons.length).toBeGreaterThan(0);
    for (const bouton of boutons) {
      const champ = bouton.parentElement!.querySelector('input') as HTMLInputElement;
      await user.click(bouton);
      const calendrier = await screen.findByRole('dialog', { name: 'Calendrier' });
      expect(ancetresRognants(calendrier)).toEqual([]);
      await user.click(calendrier.querySelector(`button[data-date="${premierDuMois}"]`) as HTMLElement);
      await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Calendrier' })).toBeNull());
      expect(champ).toHaveValue(isoToFr(premierDuMois));
      // Le choix d'un jour ne ferme pas la fenêtre.
      expect(dialogue).toBeInTheDocument();
    }
  });

  it('ModalShell : le fond plein écran porte le défilement, la fenêtre arrondie ne défile pas', () => {
    renderWithProviders(
      <ModalShell title="Fenêtre" onClose={() => {}}>
        <p>Contenu</p>
      </ModalShell>,
    );
    const dialogue = screen.getByRole('dialog');
    expect(dialogue.className).not.toMatch(ROGNE);
    const fond = dialogue.closest('[data-modal-fond]') as HTMLElement;
    expect(fond.className).toMatch(/overflow-y-auto/);
    // Marges portées par un cadre intérieur (l'ancien WebKit ignorait le padding bas d'un flex qui défile).
    const cadre = dialogue.parentElement as HTMLElement;
    expect(cadre.parentElement).toBe(fond);
    expect(cadre.className).toMatch(/min-h-full/);
    expect(cadre.className).toMatch(/(^|\s)p-4(\s|$)/);
    expect(fond.className).not.toMatch(/(^|\s)(flex|p-\d)/);
    // Fenêtre plus haute que l'écran : centrée par `m-auto` (son haut reste accessible).
    expect(dialogue.className).toMatch(/(^|\s)m-auto(\s|$)/);
  });
});

describe('Lot M — le fond ne ferme la fenêtre que pour un vrai clic à côté', () => {
  function rendre() {
    const onClose = vi.fn();
    renderWithProviders(
      <ModalShell title="Fenêtre" onClose={onClose}>
        <input aria-label="Champ" />
      </ModalShell>,
    );
    const fond = screen.getByRole('dialog').closest('[data-modal-fond]') as HTMLElement;
    return { onClose, fond, cadre: screen.getByRole('dialog').parentElement as HTMLElement };
  }

  it('clic sur le fond ou sur la marge du cadre : ferme', () => {
    const { onClose, fond, cadre } = rendre();
    fireEvent.mouseDown(cadre);
    fireEvent.click(cadre);
    expect(onClose).toHaveBeenCalledTimes(1);
    fireEvent.mouseDown(fond);
    fireEvent.click(fond);
    expect(onClose).toHaveBeenCalledTimes(2);
  });

  it('sélection commencée dans un champ et relâchée sur le fond : ne ferme pas', () => {
    const { onClose, fond } = rendre();
    fireEvent.mouseDown(screen.getByLabelText('Champ'));
    fireEvent.click(fond);
    expect(onClose).not.toHaveBeenCalled();
  });

  it('pression sur la barre de défilement du fond : ne ferme pas', () => {
    const { onClose, fond } = rendre();
    Object.defineProperty(fond, 'offsetWidth', { configurable: true, value: 1000 });
    Object.defineProperty(fond, 'clientWidth', { configurable: true, value: 985 });
    fireEvent.mouseDown(fond, { clientX: 990 });
    fireEvent.click(fond, { clientX: 990 });
    expect(onClose).not.toHaveBeenCalled();
    // À gauche de la barre : clic ordinaire sur le fond.
    fireEvent.mouseDown(fond, { clientX: 10 });
    fireEvent.click(fond, { clientX: 10 });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('saisie en cours (dirty) : le fond ne ferme jamais', () => {
    const onClose = vi.fn();
    renderWithProviders(
      <ModalShell title="Fenêtre" onClose={onClose} dirty>
        <p>Contenu</p>
      </ModalShell>,
    );
    const fond = screen.getByRole('dialog').closest('[data-modal-fond]') as HTMLElement;
    fireEvent.mouseDown(fond);
    fireEvent.click(fond);
    expect(onClose).not.toHaveBeenCalled();
  });
});

// Fenêtres des fiches travailleur contenant des champs date : fond plein écran qui défile,
// fenêtre centrée par `m-auto` (son haut reste accessible quand elle dépasse l'écran).
describe('Lot M — fenêtres travailleur : fond défilant, fenêtre centrée par m-auto', () => {
  const FOND = /className="fixed inset-0 bg-black\/50[^"]*"/;
  it.each([
    ['src/modules/travailleurs/HabilitationTab.tsx', 3],
    // Lot O2 : la fiche travailleur se modifie section par section (plus de fenêtre à formulaire).
    ['src/modules/travailleurs/TravailleurFiche.tsx', 0],
    ['src/modules/travailleurs/TravailleursList.tsx', 1],
  ] as const)('%s', (fichier, attendues) => {
    const lignes = readFileSync(resolve(__dirname, '../../../..', fichier), 'utf-8').split('\n');
    const debuts = lignes.map((l, i) => (FOND.test(l) ? i : -1)).filter(i => i >= 0);
    // Fenêtres à formulaire seulement : les confirmations n'en ont pas.
    const formulaires = debuts.filter((i, k) => {
      const bloc = lignes.slice(i, debuts[k + 1] ?? lignes.length).join('\n');
      return /<DateInput|<TravailleurFormFields|<VisiteMedicaleMode|<Input[\s>]/.test(bloc);
    });
    expect(formulaires).toHaveLength(attendues);
    for (const i of formulaires) {
      expect(lignes[i], `${fichier}:${i + 1}`).toMatch(/overflow-y-auto/);
      expect(lignes.slice(i + 1, i + 4).join(' '), `${fichier}:${i + 2}`).toMatch(/[\s"]m-auto[\s"]/);
    }
  });
});

// Lot M (revue UI cycle 1) : `space-y-*` d'une page ajoute `margin-top` à tout enfant sauf le
// premier, y compris un fond `position: fixed` : le fond décalé de 16 px laissait une bande non
// assombrie en haut de l'écran. Chaque fond plein écran neutralise cette marge.
describe('Lot M — fond plein écran sans marge héritée de space-y', () => {
  it('ModalShell : marge haute nulle sur le fond', () => {
    renderWithProviders(<ModalShell title="Test" onClose={vi.fn()}><p>x</p></ModalShell>);
    const fond = screen.getByRole('dialog').closest('[data-modal-fond]') as HTMLElement;
    expect(fond.style.marginTop).toBe('0px');
  });

  it('tous les fonds `fixed inset-0` du code source ont marginTop: 0', () => {
    const racine = resolve(__dirname, '../../..');
    const fichiers = [
      'components/layout/FirstSetupModal.tsx', 'modules/appareils/AppareilFiche.tsx',
      'modules/appareils/AppareilModals.tsx', 'modules/auth/ReinitialisationApplication.tsx',
      'modules/dashboard/Dashboard.tsx', 'modules/travailleurs/HabilitationTab.tsx',
      'modules/travailleurs/TravailleurFiche.tsx', 'modules/travailleurs/TravailleursList.tsx',
    ];
    for (const f of fichiers) {
      const lignes = readFileSync(resolve(racine, f), 'utf8').split(/\r?\n/);
      lignes.forEach((ligne, i) => {
        if (!ligne.includes('fixed inset-0')) return;
        const contexte = lignes.slice(Math.max(0, i - 2), i + 1).join(' ');
        expect(contexte, `${f}:${i + 1}`).toContain('marginTop: 0');
      });
    }
  });
});
