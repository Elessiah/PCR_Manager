import { describe, it, expect, beforeEach, vi } from 'vitest';
import { Routes, Route } from 'react-router';
import { invoke } from '@tauri-apps/api/core';
import { renderWithProviders, screen } from '../../../test/test-utils';
import AppShell from '../AppShell';

// Lot T : AppShell charge la liste des établissements avant d'afficher quoi que ce soit.
beforeEach(() => {
  vi.mocked(invoke).mockImplementation(async (cmd: string) => {
    if (cmd === 'etablissement_list') return [{ id: 1, denomination: 'Clinique A' }];
    if (cmd.endsWith('_list')) return [];
    return null;
  });
});

describe('AppShell', () => {
  const AppShellWrapper = () => (
    <Routes>
      <Route path="/" element={<AppShell />}>
        <Route index element={<div data-testid="outlet-content">Dashboard Content</div>} />
      </Route>
    </Routes>
  );
  const rendre = async () => {
    const r = renderWithProviders(<AppShellWrapper />, { route: '/' });
    await screen.findByTestId('outlet-content');
    return r;
  };

  it('should render sidebar with navigation links', async () => {
    await rendre();

    expect(screen.getByRole('link', { name: /dashboard/i })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /travailleurs/i })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /appareils/i })).toBeInTheDocument();
  });

  it('should render outlet content', async () => {
    await rendre();

    expect(screen.getByTestId('outlet-content')).toBeInTheDocument();
    expect(screen.getByText('Dashboard Content')).toBeInTheDocument();
  });

  it('should have correct grid layout', async () => {
    const { container } = await rendre();

    const mainDiv = container.querySelector('.grid');
    expect(mainDiv).toBeInTheDocument();
    expect(mainDiv).toHaveClass('grid-cols-[240px_1fr]');
  });

  // Lot M (M2) : dans la colonne flex défilante <main>, une page longue comprimait l'en-tête
  // (chemin + cloche) ; sur macOS Catalina il passait à moitié sous la barre de la fenêtre.
  it('Lot M : ni l’en-tête ni le contenu ne se compriment dans la colonne défilante', async () => {
    await rendre();
    const main = screen.getByRole('main');
    expect(main).toHaveClass('flex', 'flex-col', 'overflow-auto');
    const enfants = Array.from(main.children);
    expect(enfants[0].tagName).toBe('HEADER');
    enfants.forEach(enfant => expect(enfant).toHaveClass('shrink-0'));
  });

  it('Lot M : la ligne de la grille et la colonne défilante sont bornées à la fenêtre', async () => {
    const { container } = await rendre();
    expect(container.querySelector('.grid')).toHaveClass('grid-rows-[minmax(0,1fr)]', 'h-screen');
    expect(screen.getByRole('main')).toHaveClass('min-h-0');
  });

  it('should render brand name in sidebar', async () => {
    await rendre();

    // The sidebar displays "Gestionnaire PCR" as the brand name.
    expect(screen.getAllByText('Gestionnaire PCR').length).toBeGreaterThanOrEqual(1);
  });

  it('should display all sidebar navigation links', async () => {
    await rendre();

    expect(screen.getByRole('link', { name: /établissement/i })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: /actions/i })).toBeInTheDocument();
  });
});
