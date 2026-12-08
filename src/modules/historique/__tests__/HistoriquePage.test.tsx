// Page « Historique » (lot R) : sections repliables, filtres, liens, états vides, export PDF.
import { describe, it, expect, beforeEach, vi } from 'vitest';
import { screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import HistoriquePage, { appareilAOuvrir } from '../HistoriquePage';
import { renderWithProviders } from '../../../test/test-utils';
import { focusManager } from '@tanstack/react-query';
import { act } from '@testing-library/react';
import { appareil, donneesMultiAnnees, preventive } from '../../../lib/__tests__/historiqueFixtures';
import { LIGNES_PAR_PAGE } from '../HistoriqueControles';
import type { HistoriqueControles } from '../../../types/domain';

vi.mock('@tauri-apps/api/core');

function mockHistorique(h: HistoriqueControles, extra: Record<string, (args: unknown) => unknown> = {}) {
  vi.mocked(invoke).mockImplementation((cmd: string, args?: unknown) => {
    if (extra[cmd]) return Promise.resolve().then(() => extra[cmd](args));
    switch (cmd) {
      case 'historique_controles': return Promise.resolve(h);
      case 'etablissement_get': return Promise.resolve({ id: 1, denomination: 'Clinique Démo' });
      default: return Promise.resolve(null);
    }
  });
}

const bouton = (nom: string) => screen.findByRole('button', { name: new RegExp(`^${nom}`) });

describe('HistoriquePage', () => {
  beforeEach(() => {
    vi.clearAllMocks();
  });

  it('un seul appel au backend pour tous les appareils', async () => {
    mockHistorique(donneesMultiAnnees());
    renderWithProviders(<HistoriquePage />, { route: '/historique' });
    await bouton('Arceau A');
    const appels = vi.mocked(invoke).mock.calls.map(c => c[0]);
    expect(appels.filter(c => c === 'historique_controles')).toHaveLength(1);
    expect(vi.mocked(invoke)).toHaveBeenCalledWith('historique_controles', { etablissementId: 1, appareilId: null });
    for (const c of ['verification_list', 'controle_qualite_list', 'panne_list', 'preventive_list', 'document_list']) expect(appels).not.toContain(c);
  });

  it('sections repliées par défaut, comptes par type dans l\'en-tête, ouverture au clic et au clavier', async () => {
    const user = userEvent.setup();
    mockHistorique(donneesMultiAnnees());
    renderWithProviders(<HistoriquePage />, { route: '/historique' });
    const a = await bouton('Arceau A');
    const b = await bouton('Mobile B');
    expect(a).toHaveAttribute('aria-expanded', 'false');
    expect(b).toHaveAttribute('aria-expanded', 'false');
    expect(a).toHaveAccessibleName(/^Arceau A\s*, 6 contrôles qualité, 3 vérifications techniques, 1 maintenance$/);
    expect(screen.getByText('6 CQ · 3 VT · 1 maintenance')).toBeInTheDocument();
    expect(screen.queryByRole('list', { name: /Arceau A : 2025/ })).not.toBeInTheDocument();

    await user.click(a);
    expect(a).toHaveAttribute('aria-expanded', 'true');
    expect(a).toHaveAttribute('aria-controls', 'historique-panneau-1');
    // Sous-titres par année, du plus récent au plus ancien.
    const annees = within(document.getElementById('historique-panneau-1')!).getAllByRole('heading', { level: 3 }).map(h => h.textContent);
    expect(annees).toEqual(['2025', '2024', '2023', '2022']);

    b.focus();
    await user.keyboard('{Enter}');
    expect(b).toHaveAttribute('aria-expanded', 'true');
    await user.keyboard(' ');
    expect(b).toHaveAttribute('aria-expanded', 'false');
  });

  it('lecture seule : aucun bouton de modification ni de suppression ; liens vers la fiche', async () => {
    const user = userEvent.setup();
    mockHistorique(donneesMultiAnnees());
    renderWithProviders(<HistoriquePage />, { route: '/historique' });
    await user.click(await bouton('Arceau A'));
    await user.click(await bouton('Mobile B'));
    expect(screen.queryByRole('button', { name: /Modifier|Supprimer|Joindre|Remplacer|Retirer|Saisir/ })).not.toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Ouvrir la fiche Arceau A' })).toHaveAttribute('href', '/appareils/1');
    // Chaque entrée mène à l'onglet « Historique » de la fiche, qui liste toutes les entrées
    // avec leurs actions (les autres onglets ne montrent que les dernières).
    const lienPanne = screen.getByRole('link', { name: /^Ouvrir la fiche Mobile B, onglet Historique : Panne : Générateur du 15\/06\/2024/ });
    expect(lienPanne).toHaveAttribute('href', '/appareils/2?onglet=historique');
    const lienVt = screen.getByRole('link', { name: /^Ouvrir la fiche Arceau A, onglet Historique : Vérification technique externe du 01\/05\/2022/ });
    expect(lienVt).toHaveAttribute('href', '/appareils/1?onglet=historique');
    // Rapport joint : consultable (ouvrir / enregistrer), sans le remplacer.
    expect(screen.getAllByRole('button', { name: /Ouvrir/ }).length).toBeGreaterThan(0);
  });

  it('un seul appareil correspond aux filtres : section ouverte d\'office', async () => {
    const user = userEvent.setup();
    mockHistorique(donneesMultiAnnees());
    renderWithProviders(<HistoriquePage />, { route: '/historique' });
    await bouton('Arceau A');
    await user.selectOptions(screen.getByLabelText('Type'), 'panne');
    expect(screen.queryByRole('button', { name: /^Arceau A/ })).not.toBeInTheDocument();
    expect(await bouton('Mobile B')).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByTestId('historique-resume')).toHaveTextContent('1 entrée · 1 appareil (filtres appliqués)');
  });

  it('filtre par période : bornes cohérentes, entrées hors période masquées', async () => {
    const user = userEvent.setup();
    mockHistorique(donneesMultiAnnees());
    renderWithProviders(<HistoriquePage />, { route: '/historique' });
    await bouton('Arceau A');
    await user.selectOptions(screen.getByLabelText("À l'année"), '2022');
    await user.selectOptions(screen.getByLabelText("De l'année"), '2025');
    // « De » après « À » : « À » suit.
    expect(screen.getByLabelText("À l'année")).toHaveValue('2025');
    expect(screen.queryByRole('button', { name: /^Mobile B/ })).toBeNull();
    const a = await bouton('Arceau A');
    expect(a).toHaveAttribute('aria-expanded', 'true');
    expect(within(document.getElementById('historique-panneau-1')!).getAllByRole('heading', { level: 3 }).map(h => h.textContent)).toEqual(['2025']);
  });

  it('aucun résultat : message et réinitialisation des filtres', async () => {
    const user = userEvent.setup();
    const d = donneesMultiAnnees();
    d.pannes = [];
    mockHistorique(d);
    renderWithProviders(<HistoriquePage />, { route: '/historique' });
    await bouton('Arceau A');
    await user.selectOptions(screen.getByLabelText('Type'), 'panne');
    expect(screen.getByTestId('historique-aucun-resultat')).toHaveTextContent('Aucune entrée ne correspond aux filtres.');
    expect(screen.getByRole('button', { name: 'Exporter en PDF' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: 'Réinitialiser les filtres' }));
    expect(await bouton('Arceau A')).toBeInTheDocument();
    expect(screen.getByLabelText('Type')).toHaveValue('tous');
  });

  it('aucun appareil : état vide', async () => {
    mockHistorique({ appareils: [], controles: [], verifications: [], grilles: [], pannes: [], preventives: [], documents: [] });
    renderWithProviders(<HistoriquePage />, { route: '/historique' });
    expect(await screen.findByTestId('historique-vide')).toHaveTextContent('Aucun appareil enregistré');
  });

  it('appareil sans entrée : section présente, message dans la section', async () => {
    const user = userEvent.setup();
    mockHistorique({ appareils: [appareil(5, 'Neuf')], controles: [], verifications: [], grilles: [], pannes: [], preventives: [], documents: [] });
    renderWithProviders(<HistoriquePage />, { route: '/historique' });
    const s = await bouton('Neuf');
    expect(s).toHaveAttribute('aria-expanded', 'true');
    expect(screen.getByText('Aucun contrôle ni maintenance enregistré pour cet appareil.')).toBeInTheDocument();
    await user.click(s);
    expect(screen.queryByText('Aucun contrôle ni maintenance enregistré pour cet appareil.')).not.toBeInTheDocument();
  });

  it('?ouvrir=ID (lien depuis la fiche) : cette section ouverte, les autres repliées', async () => {
    mockHistorique(donneesMultiAnnees());
    renderWithProviders(<HistoriquePage />, { route: '/historique?ouvrir=2' });
    expect(await bouton('Mobile B')).toHaveAttribute('aria-expanded', 'true');
    expect(await bouton('Arceau A')).toHaveAttribute('aria-expanded', 'false');
  });

  it('appareilAOuvrir : seulement un entier positif', () => {
    expect(appareilAOuvrir('12')).toBe(12);
    for (const v of [null, '', '0', '-1', '1.5', 'abc', '1e3', '99999999999999999']) expect(appareilAOuvrir(v)).toBeNull();
  });

  it('tout déplier / tout replier', async () => {
    const user = userEvent.setup();
    mockHistorique(donneesMultiAnnees());
    renderWithProviders(<HistoriquePage />, { route: '/historique' });
    await bouton('Arceau A');
    await user.click(screen.getByRole('button', { name: 'Tout déplier' }));
    expect(await bouton('Arceau A')).toHaveAttribute('aria-expanded', 'true');
    expect(await bouton('Mobile B')).toHaveAttribute('aria-expanded', 'true');
    await user.click(screen.getByRole('button', { name: 'Tout replier' }));
    expect(await bouton('Mobile B')).toHaveAttribute('aria-expanded', 'false');
  });

  it('export PDF : filtres appliqués, enregistré par la commande dédiée, sans texte libre', async () => {
    const user = userEvent.setup();
    const enregistrer = vi.fn(() => true);
    mockHistorique(donneesMultiAnnees(), { historique_pdf_enregistrer: enregistrer });
    renderWithProviders(<HistoriquePage />, { route: '/historique' });
    await bouton('Arceau A');
    await user.selectOptions(screen.getByLabelText('Type'), 'maintenance');
    await user.click(screen.getByRole('button', { name: 'Exporter en PDF' }));
    await waitFor(() => expect(enregistrer).toHaveBeenCalledTimes(1));
    const { nomFichier, fileB64 } = (enregistrer.mock.calls[0] as unknown as [{ nomFichier: string; fileB64: string }])[0];
    expect(nomFichier).toMatch(/^Historique_controles_\d{4}-\d{2}-\d{2}\.pdf$/);
    const pdf = atob(fileB64);
    expect(pdf.slice(0, 5)).toBe('%PDF-');
    // Aucun appel réseau ni écriture ailleurs : seule la commande d'enregistrement reçoit le PDF.
    const autres = vi.mocked(invoke).mock.calls.filter(([, a]) => JSON.stringify(a ?? {}).includes(fileB64.slice(0, 40)));
    expect(autres).toHaveLength(1);
  });

  it("export PDF : en-tête avec l'établissement des appareils exportés seulement (revue sécurité cycle 1)", async () => {
    const user = userEvent.setup();
    const enregistrer = vi.fn(() => true);
    const d = donneesMultiAnnees();
    d.appareils = [{ ...d.appareils[0], etablissement_id: 7 }, { ...d.appareils[1], etablissement_id: 8 }];
    mockHistorique(d, { historique_pdf_enregistrer: enregistrer });
    renderWithProviders(<HistoriquePage />, { route: '/historique' });
    await bouton('Arceau A');
    // Deux établissements : aucun nom d'établissement lu.
    await user.click(screen.getByRole('button', { name: 'Exporter en PDF' }));
    await waitFor(() => expect(enregistrer).toHaveBeenCalledTimes(1));
    expect(vi.mocked(invoke).mock.calls.filter(([c]) => c === 'etablissement_get')).toHaveLength(0);
    // Filtre sur la maintenance : seul Mobile B (établissement 8) est exporté.
    await user.selectOptions(screen.getByLabelText('Type'), 'panne');
    await user.click(screen.getByRole('button', { name: 'Exporter en PDF' }));
    await waitFor(() => expect(enregistrer).toHaveBeenCalledTimes(2));
    expect(vi.mocked(invoke)).toHaveBeenCalledWith('etablissement_get', { id: 8 });
  });

  it("beaucoup d'entrées : les premières seulement, puis « Afficher les suivantes »", async () => {
    const user = userEvent.setup();
    const total = LIGNES_PAR_PAGE * 2 + 7;
    const preventives = Array.from({ length: total }, (_, i) => preventive(i + 1, 5, `${2000 + Math.floor(i / 5)}-0${(i % 5) + 1}-10`));
    mockHistorique({ appareils: [appareil(5, 'Ancien')], controles: [], verifications: [], grilles: [], pannes: [], preventives, documents: [] });
    renderWithProviders(<HistoriquePage />, { route: '/historique' });
    await bouton('Ancien');
    const lignes = () => document.querySelectorAll('#historique-panneau-5 [data-entree]').length;
    expect(lignes()).toBe(LIGNES_PAR_PAGE);
    // Les plus récentes d'abord.
    expect(screen.getAllByRole('heading', { level: 3 })[0]).toHaveTextContent(String(2000 + Math.floor((total - 1) / 5)));
    await user.click(screen.getByRole('button', { name: `Afficher les entrées suivantes de Ancien (${total - LIGNES_PAR_PAGE} restantes)` }));
    expect(lignes()).toBe(LIGNES_PAR_PAGE * 2);
    await user.click(screen.getByRole('button', { name: /^Afficher les entrées suivantes de Ancien \(7 restantes\)/ }));
    expect(lignes()).toBe(total);
    expect(screen.queryByRole('button', { name: /Afficher les entrées suivantes/ })).not.toBeInTheDocument();
  });

  it('borne haute de la période : « Fin » (aucune année maximale)', async () => {
    mockHistorique(donneesMultiAnnees());
    renderWithProviders(<HistoriquePage />, { route: '/historique' });
    await bouton('Arceau A');
    const max = screen.getByLabelText("À l'année") as HTMLSelectElement;
    expect(max.options[0].textContent).toBe('Fin');
    expect(max.value).toBe('');
    expect(screen.queryByRole('option', { name: "Aujourd'hui" })).not.toBeInTheDocument();
  });

  it("échec d'un rafraîchissement : les données affichées restent, sans message d'erreur", async () => {
    mockHistorique(donneesMultiAnnees());
    renderWithProviders(<HistoriquePage />, { route: '/historique' });
    await bouton('Arceau A');
    vi.mocked(invoke).mockImplementation(() => Promise.reject(new Error('base fermée')));
    act(() => {
      focusManager.setFocused(false);
      focusManager.setFocused(true);
    });
    await waitFor(() => expect(vi.mocked(invoke).mock.calls.filter(c => c[0] === 'historique_controles').length).toBeGreaterThanOrEqual(2));
    await new Promise(r => setTimeout(r, 20));
    expect(await bouton('Arceau A')).toBeInTheDocument();
    expect(screen.queryByText(/Impossible de charger l'historique/)).not.toBeInTheDocument();
    focusManager.setFocused(undefined);
  });

  it("premier chargement en échec : message d'erreur", async () => {
    vi.mocked(invoke).mockImplementation(() => Promise.reject(new Error('base fermée')));
    renderWithProviders(<HistoriquePage />, { route: '/historique' });
    expect(await screen.findByText(/base fermée|Impossible de charger l'historique/)).toBeInTheDocument();
  });
});
