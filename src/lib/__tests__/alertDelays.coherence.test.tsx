/**
 * Cohérence du statut « À prévoir » d'un item d'habilitation entre la page Actions,
 * le tableau de bord et la fiche travailleur (onglet Habilitation).
 *
 * Date de référence : 2026-05-27. Formation RP travailleurs réalisée le 27/07/2023 → échéance 27/07/2026
 * (dans 2 mois). Règle commune (src/lib/alertDelays.ts) : délai travailleur > établissement > défaut.
 *  - délai par défaut (1 mois)          → « À jour » partout (absente d'Actions / Échéances prioritaires) ;
 *  - délai personnalisé de 6 mois       → « À prévoir » partout ;
 *  - délai établissement de 3 mois      → « À prévoir » partout.
 */
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { renderWithProviders, screen, within, cleanup } from '../../test/test-utils';
import { invoke } from '@tauri-apps/api/core';
import Actions from '../../modules/actions/Actions';
import Dashboard from '../../modules/dashboard/Dashboard';
import HabilitationTab from '../../modules/travailleurs/HabilitationTab';
import type { Habilitation, HabilitationConfig, Travailleur } from '../../types/domain';

const FIXED_DATE = new Date('2026-05-27T00:00:00');
const ECHEANCE_FR = '27/07/2026';
const LABEL = 'Paul Durand';

const travailleur: Travailleur = {
  id: 1,
  etablissement_id: 1,
  nom: 'Durand',
  prenom: 'Paul',
  sexe: null,
  date_naissance: null,
  lieu_naissance: null,
  pays_naissance: null,
  fonction: null,
  date_debut_activite: null,
  categorie_reglementaire: null,
  numero_adeli_rpps: null,
  email: null,
  telephone: null,
  numero_securite_sociale: null,
  numero_porteur_dosimetrie_passive: null,
  numero_suivi_medical: null,
  numero_dosimetrie_operationnelle: null,
  created_at: '2025-01-01T00:00:00Z',
  updated_at: '2025-01-01T00:00:00Z',
};

const hab = (overrides: Partial<Habilitation> = {}): Habilitation => ({
  id: 1,
  travailleur_id: 1,
  dosimetrie_passive_date: null,
  dosimetrie_operationnelle_date: null,
  formation_rp_travailleurs_date: '2023-07-27', // échéance 2026-07-27, dans 2 mois
  formation_rp_patients_date: null,
  visite_medicale_date: null,
  visite_medicale_date_peremption: null,
  visite_medicale_duree_mois: null,
  updated_at: '2025-01-01T00:00:00Z',
  delai_alerte_dosimetrie_passive: null,
  delai_alerte_dosimetrie_op: null,
  delai_alerte_formation_rp_trav: null,
  delai_alerte_formation_rp_pat: null,
  delai_alerte_visite_med: null,
  ...overrides,
});

/** Config établissement par défaut (schema.sql). */
const defaultConfig: HabilitationConfig[] = [
  { item_type: 'dosimetrie_passive', delai_alerte_mois: 1 },
  { item_type: 'dosimetrie_operationnelle', delai_alerte_mois: 1 },
  { item_type: 'formation_rp_travailleur', delai_alerte_mois: 1 },
  { item_type: 'formation_rp_patient', delai_alerte_mois: 1 },
  { item_type: 'visite_medicale', delai_alerte_mois: 3 },
];

function setup(h: Habilitation, config: HabilitationConfig[] = defaultConfig) {
  vi.mocked(invoke).mockImplementation(async (cmd) => {
    switch (cmd) {
      case 'travailleur_list': return [travailleur];
      case 'travailleur_get': return travailleur;
      case 'habilitation_get_for_travailleur': return h;
      case 'habilitation_config_get': return config;
      case 'habilitation_compute':
        return { statut: 'non_validee', details: { formation_rp_ok: false, formation_rp_patients_ok: false, dosimetries_ok: false, competences_ok: true, visite_med_ok: false } };
      default: return [];
    }
  });
}

/** Statut sur la page Actions ; une échéance « À jour » n'y est pas listée. */
async function statusOnActions(): Promise<string> {
  renderWithProviders(<Actions />, { route: '/actions' });
  // La ligne « Visite médicale » (non renseignée) apparaît une fois l'habilitation chargée.
  await screen.findByText('Visite médicale', { selector: 'td' });
  const row = screen
    .queryAllByRole('row')
    .find(r => r.textContent?.includes(LABEL) && r.textContent?.includes('Formation radioprotection travailleurs'));
  const status = row ? within(row).getAllByText(/En retard|À prévoir|À jour|Non renseigné/).pop()!.textContent! : 'À jour';
  cleanup();
  return status;
}

/** Statut dans « Échéances prioritaires » du tableau de bord ; « À jour » = non listé. */
async function statusOnDashboard(): Promise<string> {
  renderWithProviders(<Dashboard />, { route: '/' });
  await screen.findByText('Échéances prioritaires');
  const cell = screen.queryByText(ECHEANCE_FR);
  const status = cell
    ? within(cell.closest('tr') as HTMLElement).getByText(/En retard|À prévoir|À jour/).textContent!
    : 'À jour';
  cleanup();
  return status;
}

/** Statut du badge « Formation RP travailleurs » sur la fiche travailleur (onglet Habilitation). */
async function statusOnFiche(): Promise<string> {
  renderWithProviders(<HabilitationTab travailleurId={1} />, { route: '/travailleurs/1' });
  const title = await screen.findByText('Formation RP travailleurs', { selector: '.font-medium' });
  const item = title.closest('[role="button"]') as HTMLElement;
  // L'échéance affichée doit être celle attendue (même calcul que Actions / Dashboard).
  expect(item.textContent).toContain(ECHEANCE_FR);
  const status = within(item).getByText(/En retard|À prévoir|À jour|Non renseigné/).textContent!;
  cleanup();
  return status;
}

async function statusEverywhere() {
  return {
    fiche: await statusOnFiche(),
    actions: await statusOnActions(),
    dashboard: await statusOnDashboard(),
  };
}

describe('Délai d\'alerte par item : même statut sur Actions, Dashboard et la fiche', () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(FIXED_DATE);
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('formation à +2 mois, délai par défaut (1 mois) → « À jour » partout', async () => {
    setup(hab());
    expect(await statusEverywhere()).toEqual({ fiche: 'À jour', actions: 'À jour', dashboard: 'À jour' });
  });

  it('formation à +2 mois, délai travailleur explicite de 1 mois → « À jour » partout', async () => {
    setup(hab({ delai_alerte_formation_rp_trav: 1 }), [{ item_type: 'formation_rp_travailleur', delai_alerte_mois: 6 }]);
    expect(await statusEverywhere()).toEqual({ fiche: 'À jour', actions: 'À jour', dashboard: 'À jour' });
  });

  it('formation à +2 mois, délai personnalisé de 6 mois → « À prévoir » partout', async () => {
    setup(hab({ delai_alerte_formation_rp_trav: 6 }));
    expect(await statusEverywhere()).toEqual({ fiche: 'À prévoir', actions: 'À prévoir', dashboard: 'À prévoir' });
  });

  it('formation à +2 mois, délai établissement de 3 mois → « À prévoir » partout', async () => {
    setup(hab(), [{ item_type: 'formation_rp_travailleur', delai_alerte_mois: 3 }]);
    expect(await statusEverywhere()).toEqual({ fiche: 'À prévoir', actions: 'À prévoir', dashboard: 'À prévoir' });
  });
});
