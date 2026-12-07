// Lot M (M1) : le calendrier des champs date ne fonctionnait pas dans les fenêtres du module
// appareils sur macOS Catalina (Safari 13.1). Cause : la fenêtre (ModalShell) était une boîte
// arrondie qui défilait (`max-h-[90vh] overflow-y-auto`) ; ce WebKit rogne alors les descendants
// `position: fixed` (le calendrier). Les fenêtres des fiches travailleur, où il fonctionne,
// défilent par leur fond plein écran. jsdom n'applique pas Tailwind : on vérifie les classes.
import { describe, it, expect, vi, beforeEach } from 'vitest';
import type React from 'react';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { renderWithProviders, screen, within, waitFor } from '../../../test/test-utils';
import {
  AppareilFormModal, ControleExterneModal, ControleInterneRealisationModal, ModalShell, VerificationFormModal,
} from '../AppareilModals';
import { ArFaitModal } from '../ArFaitModal';
import { PanneModal, PreventiveModal } from '../MaintenanceModals';
import { VtGrilleModal } from '../VtGrilleModal';
import { isoToFr, todayIso } from '../../../lib/dates';
import type { ControleQualite } from '../../../types/domain';

vi.mock('sonner', () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(invoke).mockImplementation(async () => []);
});

/** Classe qui fait d'un élément une boîte défilante ou rognante. */
const ROGNE = /(^|\s)(overflow(-[xy])?-(auto|hidden|scroll|clip)|max-h-)/;

/**
 * Aucun ancêtre du calendrier, jusqu'au fond plein écran de la fenêtre (exclu), ne doit
 * défiler ni rogner : sinon le WebKit de Catalina masque le calendrier.
 */
function ancetresRognants(calendrier: HTMLElement): string[] {
  const fautifs: string[] = [];
  let el = calendrier.parentElement;
  while (el && !el.hasAttribute('data-modal-fond')) {
    if (typeof el.className === 'string' && ROGNE.test(el.className)) fautifs.push(el.className);
    el = el.parentElement;
  }
  expect(el).not.toBeNull();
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
    const fond = dialogue.parentElement as HTMLElement;
    expect(fond).toHaveAttribute('data-modal-fond');
    expect(fond.className).toMatch(/overflow-y-auto/);
    // Fenêtre plus haute que l'écran : centrée par `m-auto` (pas `items-center`, qui rognerait le haut).
    expect(dialogue.className).toMatch(/(^|\s)m-auto(\s|$)/);
    expect(fond.className).not.toMatch(/items-center/);
  });
});
