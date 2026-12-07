// Pastille « À venir » (décision du 07/12/2026) : un élément PAS FAIT dont l'échéance est hors
// de la fenêtre d'alerte n'est pas « Valide ». Affichage seulement : le statut calculé ne change pas.
import { describe, it, expect, beforeEach, afterEach, vi } from 'vitest';
import { render, screen, within } from '@testing-library/react';
import StatutEcheance, { StatutBadge } from '../StatutEcheance';
import ControleQualiteCard from '../ControleQualiteCard';
import VerificationTechniqueCard from '../VerificationsTechniques';
import { renderWithProviders } from '../../../test/test-utils';
import { appareil, cq, vt } from '../../../lib/__tests__/historiqueFixtures';
import type { AppareilEcheance } from '../../../lib/appareilEcheances';

vi.mock('@tauri-apps/api/core');

describe('StatutBadge', () => {
  it('fait + échéance lointaine : « Valide » (vert)', () => {
    render(<StatutBadge status="valide" />);
    expect(screen.getByText('Valide')).toHaveClass('bg-okBg');
  });

  it('pas fait + échéance lointaine : « À venir », pastille d\'information, pas « Valide »', () => {
    render(<StatutBadge status="valide" fait={false} />);
    const badge = screen.getByText('À venir');
    expect(badge).not.toHaveClass('bg-okBg');
    expect(screen.queryByText('Valide')).not.toBeInTheDocument();
  });

  it('« À prévoir » et « En retard » inchangés, fait ou non', () => {
    for (const fait of [true, false]) {
      const { unmount } = render(<><StatutBadge status="a_prevoir" fait={fait} /><StatutBadge status="en_retard" fait={fait} /></>);
      expect(screen.getByText('À prévoir')).toHaveClass('bg-warnBg');
      expect(screen.getByText('En retard')).toHaveClass('bg-dangerBg');
      unmount();
    }
  });
});

describe('StatutEcheance (lignes VT / prochain CQ externe)', () => {
  it('jamais fait (aucune dernière date) + échéance lointaine : « À venir »', () => {
    render(<StatutEcheance label="VT" sub="" derniere={null} deadline="2030-01-01" status="valide" />);
    expect(screen.getByText('À venir')).toBeInTheDocument();
  });

  it('déjà fait + échéance lointaine : « Valide »', () => {
    render(<StatutEcheance label="VT" sub="" derniere="2025-06-01" deadline="2026-06-01" status="valide" />);
    expect(screen.getByText('Valide')).toBeInTheDocument();
  });
});

describe('cartes de la fiche', () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-03-01T10:00:00'));
  });
  afterEach(() => { vi.useRealTimers(); });

  it('carte CQ : internes planifiés lointains « À venir », interne réalisé « Réalisé »', () => {
    const controles = [
      cq(10, 1, 'externe', '2026-01-10', 'realise'),
      cq(11, 1, 'partiel_interne', '2026-04-10', 'realise', { controle_externe_id: 10, date_realisation: '2026-02-20' }),
      cq(12, 1, 'complet_interne', '2026-07-10', 'planifie', { controle_externe_id: 10 }),
      cq(13, 1, 'partiel_interne', '2026-10-10', 'planifie', { controle_externe_id: 10 }),
    ];
    const echeances: AppareilEcheance[] = [];
    renderWithProviders(<ControleQualiteCard appareil={appareil(1, 'A')} echeances={echeances} controles={controles} documents={[]} />);
    expect(screen.getAllByText('À venir')).toHaveLength(2);
    expect(screen.getAllByText('Réalisé').length).toBeGreaterThan(0);
    // « Valide » reste pour le prochain CQ externe (le dernier a été fait).
    expect(screen.queryAllByText('Valide').length).toBeLessThanOrEqual(1);
  });

  it('carte VT : jamais faite, échéance lointaine depuis la mise en service : « À venir »', () => {
    const echeances = [{ id: 'vt_interne', kind: 'vt_interne', status: 'valide', deadline: '2026-12-01' }] as unknown as AppareilEcheance[];
    renderWithProviders(<VerificationTechniqueCard appareil={appareil(1, 'A')} type="annuelle_interne" echeances={echeances} verifications={[]} grilles={[]} documents={[]} />);
    const carte = screen.getByRole('region', { name: /Vérification technique interne/ });
    expect(within(carte).getByText('À venir')).toBeInTheDocument();
  });

  it('carte VT : faite, échéance lointaine : « Valide »', () => {
    const echeances = [{ id: 'vt_interne', kind: 'vt_interne', status: 'valide', deadline: '2026-12-01' }] as unknown as AppareilEcheance[];
    renderWithProviders(<VerificationTechniqueCard appareil={appareil(1, 'A')} type="annuelle_interne" echeances={echeances} verifications={[vt(1, 1, 'annuelle_interne', '2025-12-01')]} grilles={[]} documents={[]} />);
    const carte = screen.getByRole('region', { name: /Vérification technique interne/ });
    expect(within(carte).getByText('Valide')).toBeInTheDocument();
  });
});

describe('info-bulle « À compléter » (cycle 1 UI/UX)', () => {
  it('donneesManquantes : un CQ interne sans date est nommé, pas une liste vide', async () => {
    const { donneesManquantes } = await import('../AppareilFiche');
    const e = (kind: AppareilEcheance['kind'], status: AppareilEcheance['status']) => ({ id: kind, kind, status, libelle: kind, deadline: null, alertMonths: 1, categorie: 'controle', appareilId: 1 }) as AppareilEcheance;
    const liste = donneesManquantes([e('vt_interne', 'valide'), e('vt_externe', 'valide'), e('cq_externe', 'valide'), e('cq_interne', 'non_applicable')]);
    expect(liste).toEqual(['date d\u2019un contrôle qualité interne']);
  });
});
