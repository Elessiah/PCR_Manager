import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { toast } from 'sonner';
import EvaluationForm, { itemsManquants, messageIncomplet, saisieCotations } from '../EvaluationForm';
import EvaluationHistorique, { derniereTerminee, libelleHistorique } from '../EvaluationHistorique';
import EvaluationsPage from '../EvaluationsPage';
import { ITEMS_GRILLE } from '../../../lib/evaluationGrille';
import type { Cotation, Evaluation, Travailleur } from '../../../types/domain';

vi.mock('sonner', () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

const travailleur: Travailleur = {
  id: 1, etablissement_id: 1, nom: 'Durand', prenom: 'Alice', sexe: null, date_naissance: null, lieu_naissance: null,
  pays_naissance: null, fonction: null, date_debut_activite: null, categorie_reglementaire: null, numero_adeli_rpps: null,
  email: null, telephone: null, numero_securite_sociale: null, numero_porteur_dosimetrie_passive: null,
  numero_suivi_medical: null, numero_dosimetrie_operationnelle: null, created_at: '', updated_at: '',
};

const items = (cotations: Cotation[]): Evaluation['items'] =>
  cotations.map((cotation, k) => ({ code: ITEMS_GRILLE[k].code, section: ITEMS_GRILLE[k].section, libelle: ITEMS_GRILLE[k].libelle, ordre: k + 1, cotation }));

const evaluation = (overrides: Partial<Evaluation> = {}): Evaluation => ({
  id: 1, travailleur_id: 1, date_evaluation: '2026-02-10', grille: 'manipulateur_ci_v1', brouillon: false, created_at: '',
  items: items(ITEMS_GRILLE.map(() => 'A')), ...overrides,
});

function mockInvoke(handlers: Record<string, (args: unknown) => unknown> = {}) {
  vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
    if (handlers[cmd]) return handlers[cmd](args);
    switch (cmd) {
      case 'travailleur_list': return [travailleur];
      case 'evaluation_list_for_travailleur': return [];
      case 'evaluation_dernieres': return [];
      case 'appareil_list':
      case 'formation_a_former':
        return [];
      default: return null;
    }
  });
}

const callsOf = (cmd: string) => vi.mocked(invoke).mock.calls.filter(([c]) => c === cmd).map(([, a]) => a);

const radio = (libelle: string, cotation: string) =>
  screen.getByRole('radio', { name: cotation, description: libelle });

// Une seule requête de rôle (14 requêtes `getByRole` avec nom accessible sur ~56 boutons radio
// dépassaient le délai de 15 s sous charge ; le test expiré continuait alors à cliquer et
// enregistrait dans le test suivant).
const coterTout = async (user: ReturnType<typeof userEvent.setup>, sauf = 0) => {
  const radios = screen.getAllByRole('radio', { name: 'Acquis' });
  expect(radios).toHaveLength(ITEMS_GRILLE.length);
  for (const r of radios.slice(sauf)) await user.click(r);
};

beforeEach(() => {
  vi.clearAllMocks();
});

describe('helpers de saisie et d\'historique', () => {
  it('itemsManquants_deuxCotes_codesRestantsDansLOrdre', () => {
    const manquants = itemsManquants({ [ITEMS_GRILLE[0].code]: 'A', [ITEMS_GRILLE[2].code]: 'E' });
    expect(manquants).toHaveLength(12);
    expect(manquants[0]).toBe(ITEMS_GRILLE[1].code);
  });

  it('saisieCotations_itemsNonCotes_ignores', () => {
    expect(saisieCotations({ [ITEMS_GRILLE[2].code]: 'N', [ITEMS_GRILLE[0].code]: 'A' })).toEqual([
      { code: ITEMS_GRILLE[0].code, cotation: 'A' },
      { code: ITEMS_GRILLE[2].code, cotation: 'N' },
    ]);
  });

  it('messageIncomplet_unItem_singulier', () => {
    expect(messageIncomplet(1)).toContain('(1 item sans cotation)');
  });

  it('messageIncomplet_plusieursItems_pluriel', () => {
    expect(messageIncomplet(3)).toContain('(3 items sans cotation)');
  });

  it('derniereTerminee_brouillonPlusRecent_ignore', () => {
    const terminee = evaluation({ id: 1, date_evaluation: '2026-01-01' });
    expect(derniereTerminee([evaluation({ id: 2, date_evaluation: '2026-02-01', brouillon: true }), terminee])).toBe(terminee);
  });

  it('derniereTerminee_memeDate_idLePlusGrand', () => {
    const recente = evaluation({ id: 5 });
    expect(derniereTerminee([evaluation({ id: 4 }), recente])).toBe(recente);
  });

  it('libelleHistorique_brouillon_nombreDItemsCotes', () => {
    expect(libelleHistorique(evaluation({ brouillon: true, items: items(['A', 'E']) }))).toBe('2 items cotés sur 14');
  });

  it('libelleHistorique_terminee_resultat', () => {
    expect(libelleHistorique(evaluation({ items: items(['A', 'E']) }))).toBe('Non habilité au poste : 1 item à acquérir');
  });
});

describe('EvaluationForm', () => {
  it('enregistrer_grilleIncomplete_messageSansEnvoi', async () => {
    mockInvoke();
    const user = userEvent.setup();
    renderWithProviders(<EvaluationForm />, { route: '/evaluations/nouvelle?travailleur=1', path: '/evaluations/nouvelle' });
    await screen.findByRole('heading', { name: 'Rédiger une évaluation' });

    await coterTout(user, 1);
    await user.click(screen.getByRole('button', { name: "Enregistrer l'évaluation" }));

    expect(await screen.findByText(/\(1 item sans cotation\)/)).toBeInTheDocument();
    expect(callsOf('evaluation_create')).toEqual([]);
  });

  it('enregistrerBrouillon_grilleIncomplete_envoieBrouillon', async () => {
    mockInvoke();
    const user = userEvent.setup();
    renderWithProviders(<EvaluationForm />, { route: '/evaluations/nouvelle?travailleur=1', path: '/evaluations/nouvelle' });
    await screen.findByRole('heading', { name: 'Rédiger une évaluation' });

    await user.click(radio(ITEMS_GRILLE[0].libelle, 'En cours'));
    await user.click(screen.getByRole('button', { name: 'Enregistrer en brouillon' }));

    await waitFor(() => expect(callsOf('evaluation_create')).toEqual([
      expect.objectContaining({ travailleurId: 1, brouillon: true, items: [{ code: ITEMS_GRILLE[0].code, cotation: 'E' }] }),
    ]));
    expect(toast.success).toHaveBeenCalledWith('Brouillon enregistré');
  });

  it('enregistrer_grilleComplete_envoieLaDateISODuJour', async () => {
    mockInvoke();
    const user = userEvent.setup();
    renderWithProviders(<EvaluationForm />, { route: '/evaluations/nouvelle?travailleur=1', path: '/evaluations/nouvelle' });
    await screen.findByRole('heading', { name: 'Rédiger une évaluation' });

    await coterTout(user);
    await user.click(screen.getByRole('button', { name: "Enregistrer l'évaluation" }));

    await waitFor(() => expect(callsOf('evaluation_create')).toHaveLength(1));
    const envoi = callsOf('evaluation_create')[0] as { dateEvaluation: string; items: unknown[]; brouillon: boolean };
    expect(envoi.dateEvaluation).toMatch(/^\d{4}-\d{2}-\d{2}$/);
    expect(envoi.items).toHaveLength(14);
    expect(envoi.brouillon).toBe(false);
  });

  it('enregistrer_erreurBackend_messageAffiche', async () => {
    mockInvoke({ evaluation_create: () => { throw "Une évaluation de ce travailleur existe déjà à cette date : modifiez-la dans l'historique plutôt que d'en créer une nouvelle."; } });
    const user = userEvent.setup();
    renderWithProviders(<EvaluationForm />, { route: '/evaluations/nouvelle?travailleur=1', path: '/evaluations/nouvelle' });
    await screen.findByRole('heading', { name: 'Rédiger une évaluation' });

    await coterTout(user);
    await user.click(screen.getByRole('button', { name: "Enregistrer l'évaluation" }));

    expect(await screen.findByText(/existe déjà à cette date/)).toBeInTheDocument();
  });

  it('modifier_evaluationExistante_preremplieEtEnvoieUpdate', async () => {
    mockInvoke({ evaluation_list_for_travailleur: () => [evaluation({ id: 7, items: items(ITEMS_GRILLE.map(() => 'A')) })] });
    const user = userEvent.setup();
    renderWithProviders(<EvaluationForm />, { route: '/evaluations/7/modifier?travailleur=1', path: '/evaluations/:id/modifier' });
    await screen.findByRole('heading', { name: "Modifier l'évaluation" });

    expect(radio(ITEMS_GRILLE[0].libelle, 'Acquis')).toBeChecked();
    await user.click(radio(ITEMS_GRILLE[0].libelle, 'Non acquis'));
    await user.click(screen.getByRole('button', { name: "Enregistrer l'évaluation" }));

    await waitFor(() => expect(callsOf('evaluation_update')).toEqual([
      expect.objectContaining({ id: 7, dateEvaluation: '2026-02-10', brouillon: false }),
    ]));
    expect(callsOf('evaluation_create')).toEqual([]);
  });

  it('modifier_evaluationDisparue_pageIntrouvable', async () => {
    mockInvoke({ evaluation_list_for_travailleur: () => [] });
    renderWithProviders(<EvaluationForm />, { route: '/evaluations/7/modifier?travailleur=1', path: '/evaluations/:id/modifier' });
    expect(await screen.findByRole('heading', { name: 'Évaluation introuvable' })).toBeInTheDocument();
  });
});

describe('EvaluationHistorique', () => {
  it('supprimer_confirmationInline_appelleDeleteEtToast', async () => {
    mockInvoke({ evaluation_list_for_travailleur: () => [evaluation({ id: 3 })] });
    const user = userEvent.setup();
    renderWithProviders(<EvaluationHistorique travailleur={travailleur} />);

    await user.click(await screen.findByRole('button', { name: "Supprimer l'évaluation du 10/02/2026" }));
    await user.click(screen.getByRole('button', { name: 'Supprimer' }));

    await waitFor(() => expect(callsOf('evaluation_delete')).toEqual([{ id: 3 }]));
    expect(toast.success).toHaveBeenCalledWith('Évaluation supprimée');
  });

  it('supprimer_annuler_aucunAppel', async () => {
    mockInvoke({ evaluation_list_for_travailleur: () => [evaluation({ id: 3 })] });
    const user = userEvent.setup();
    renderWithProviders(<EvaluationHistorique travailleur={travailleur} />);

    await user.click(await screen.findByRole('button', { name: "Supprimer l'évaluation du 10/02/2026" }));
    await user.click(screen.getByRole('button', { name: 'Annuler' }));

    expect(screen.queryByText("Supprimer l'évaluation du 10/02/2026 ?")).not.toBeInTheDocument();
    expect(callsOf('evaluation_delete')).toEqual([]);
  });

  it('brouillon_aucunBoutonPdf', async () => {
    mockInvoke({ evaluation_list_for_travailleur: () => [evaluation({ id: 3, brouillon: true, items: items(['A']) })] });
    renderWithProviders(<EvaluationHistorique travailleur={travailleur} />);

    await screen.findByRole('button', { name: "Modifier l'évaluation du 10/02/2026" });
    expect(screen.queryByRole('button', { name: /Exporter en PDF/ })).not.toBeInTheDocument();
  });

  it('voir_evaluation_afficheLesCotations', async () => {
    mockInvoke({ evaluation_list_for_travailleur: () => [evaluation({ id: 3 })] });
    const user = userEvent.setup();
    renderWithProviders(<EvaluationHistorique travailleur={travailleur} />);

    await user.click(await screen.findByRole('button', { name: "Voir l'évaluation du 10/02/2026" }));

    expect(screen.getByText(ITEMS_GRILLE[13].libelle)).toBeInTheDocument();
  });

  it('exporterPdf_enregistre_toastPdfEnregistreEtNomDeFichier', async () => {
    mockInvoke({
      evaluation_list_for_travailleur: () => [evaluation({ id: 3 })],
      etablissement_get: () => ({ id: 1, denomination: 'Clinique', adresse: null, code_postal: null, ville: null }),
      evaluation_pdf_enregistrer: () => true,
    });
    const user = userEvent.setup();
    renderWithProviders(<EvaluationHistorique travailleur={travailleur} />);

    await user.click(await screen.findByRole('button', { name: "Exporter en PDF l'évaluation du 10/02/2026" }));

    await waitFor(() => expect(toast.success).toHaveBeenCalledWith('PDF enregistré'));
    const envoi = callsOf('evaluation_pdf_enregistrer')[0] as { evaluationId: number; nomFichier: string; fileB64: string };
    expect(envoi.evaluationId).toBe(3);
    expect(envoi.nomFichier).toBe('Evaluation_DURAND_Alice_2026-02-10.pdf');
    expect(atob(envoi.fileB64).startsWith('%PDF-')).toBe(true);
  });

  it('exporterPdf_enregistrementAnnule_aucunToast', async () => {
    mockInvoke({
      evaluation_list_for_travailleur: () => [evaluation({ id: 3 })],
      evaluation_pdf_enregistrer: () => null,
    });
    const user = userEvent.setup();
    renderWithProviders(<EvaluationHistorique travailleur={travailleur} />);

    await user.click(await screen.findByRole('button', { name: "Exporter en PDF l'évaluation du 10/02/2026" }));

    await waitFor(() => expect(callsOf('evaluation_pdf_enregistrer')).toHaveLength(1));
    expect(toast.success).not.toHaveBeenCalled();
    expect(toast.error).not.toHaveBeenCalled();
  });

  it('exporterPdf_erreurBackend_toastErreur', async () => {
    mockInvoke({
      evaluation_list_for_travailleur: () => [evaluation({ id: 3 })],
      evaluation_pdf_enregistrer: () => { throw "Impossible d'exporter l'évaluation : elle n'existe plus. Rechargez la page."; },
    });
    const user = userEvent.setup();
    renderWithProviders(<EvaluationHistorique travailleur={travailleur} />);

    await user.click(await screen.findByRole('button', { name: "Exporter en PDF l'évaluation du 10/02/2026" }));

    await waitFor(() => expect(toast.error).toHaveBeenCalledWith(expect.stringContaining("elle n'existe plus")));
  });
});

describe('EvaluationsPage', () => {
  it('liste_travailleurEvalue_dateEtResultatDeLaDerniereEvaluation', async () => {
    mockInvoke({ evaluation_dernieres: () => [{ travailleur_id: 1, evaluation_id: 3, date_evaluation: '2026-02-10', non_acquis: ['x', 'y'] }] });
    renderWithProviders(<EvaluationsPage />, { route: '/evaluations' });

    const ligne = (await screen.findByText(/Durand/)).closest('tr')!;
    await waitFor(() => expect(ligne).toHaveTextContent('10/02/2026'));
    expect(ligne).toHaveTextContent('Non habilité au poste : 2 items à acquérir');
  });

  it('liste_travailleurNonEvalue_nonEvalue', async () => {
    mockInvoke();
    renderWithProviders(<EvaluationsPage />, { route: '/evaluations' });

    const ligne = (await screen.findByText(/Durand/)).closest('tr')!;
    expect(ligne).toHaveTextContent('Non évalué');
  });
});

describe('lot F — revue UI/UX cycle 1', () => {
  it('annuler_saisieModifiee_demandeConfirmationPuisAbandonne', async () => {
    mockInvoke();
    const user = userEvent.setup();
    renderWithProviders(<EvaluationForm />, { route: '/evaluations/nouvelle?travailleur=1', path: '/evaluations/nouvelle' });
    await screen.findByRole('heading', { name: 'Rédiger une évaluation' });

    await user.click(radio(ITEMS_GRILLE[0].libelle, 'Acquis'));
    await user.click(screen.getByRole('button', { name: 'Annuler' }));
    expect(screen.getByRole('alert')).toHaveTextContent('Abandonner la saisie ?');
    expect(screen.getByRole('button', { name: 'Abandonner la saisie' })).toBeInTheDocument();
  });

  it('travailleurPeriime_urlInconnue_listeResteChoisissable', async () => {
    mockInvoke();
    renderWithProviders(<EvaluationForm />, { route: '/evaluations/nouvelle?travailleur=999', path: '/evaluations/nouvelle' });
    await screen.findByRole('option', { name: /Durand Alice/ });
    expect(screen.getByLabelText(/Travailleur/)).toBeEnabled();
  });

  it('lotT_travailleurDUnAutreEtablissement_enregistrementBloque', async () => {
    mockInvoke();
    const user = userEvent.setup();
    renderWithProviders(<EvaluationForm />, { route: '/evaluations/nouvelle?travailleur=999', path: '/evaluations/nouvelle' });
    await screen.findByRole('option', { name: /Durand Alice/ });
    await coterTout(user);
    await user.click(screen.getByRole('button', { name: "Enregistrer l'évaluation" }));
    expect(await screen.findByText('Choisissez le travailleur évalué.')).toBeInTheDocument();
    expect(callsOf('evaluation_create')).toEqual([]);
  });

  it('lotT_modifierEvaluationDUnAutreEtablissement_pageIntrouvable', async () => {
    mockInvoke({ evaluation_list_for_travailleur: () => [evaluation({ id: 7 })] });
    renderWithProviders(<EvaluationForm />, { route: '/evaluations/7/modifier?travailleur=999', path: '/evaluations/:id/modifier' });
    expect(await screen.findByRole('heading', { name: 'Évaluation introuvable' })).toBeInTheDocument();
  });

  it('supprimer_annuler_rendLeFocusAuBoutonSupprimer', async () => {
    mockInvoke({ evaluation_list_for_travailleur: () => [evaluation({ id: 3 })] });
    const user = userEvent.setup();
    renderWithProviders(<EvaluationHistorique travailleur={travailleur} />);
    await user.click(await screen.findByRole('button', { name: "Supprimer l'évaluation du 10/02/2026" }));
    await user.click(screen.getByRole('button', { name: 'Annuler' }));
    await waitFor(() => expect(screen.getByRole('button', { name: "Supprimer l'évaluation du 10/02/2026" })).toHaveFocus());
  });

  it('page_dernieresEnErreur_affichageIndisponibleEtAlerte', async () => {
    mockInvoke({ evaluation_dernieres: () => { throw new Error('boom'); } });
    renderWithProviders(<EvaluationsPage />);
    expect(await screen.findByText(/ne sont pas fiables/)).toBeInTheDocument();
    expect(screen.queryByText('Non évalué')).not.toBeInTheDocument();
  });

  it('enregistrer_sansTravailleur_neSurlignePasLesItems', async () => {
    mockInvoke();
    const user = userEvent.setup();
    const { container } = renderWithProviders(<EvaluationForm />, { route: '/evaluations/nouvelle', path: '/evaluations/nouvelle' });
    await screen.findByRole('heading', { name: 'Rédiger une évaluation' });
    await user.click(screen.getByRole('button', { name: "Enregistrer l'évaluation" }));
    expect(await screen.findByText('Choisissez le travailleur évalué.')).toBeInTheDocument();
    expect(container.querySelectorAll('tr[data-item].bg-warnBg')).toHaveLength(0);
  });
});

describe('lot F — revue données cycle 1 : résultat de la dernière évaluation (onglet Habilitation)', () => {
  const resultatAffiche = async () => {
    const date = await screen.findByText(/^Dernière évaluation le/);
    return { badge: date.previousElementSibling?.textContent, date: date.textContent };
  };

  it('badge_derniereToutA_habiliteAuPoste', async () => {
    mockInvoke({ evaluation_list_for_travailleur: () => [evaluation({ id: 3 })] });
    renderWithProviders(<EvaluationHistorique travailleur={travailleur} />);

    expect(await resultatAffiche()).toEqual({ badge: 'Habilité au poste', date: 'Dernière évaluation le 10/02/2026' });
  });

  it('badge_derniereAvecItemsNonAcquis_nonHabiliteAvecLeNombre', async () => {
    const cotations = ITEMS_GRILLE.map((): Cotation => 'A');
    cotations[0] = 'E';
    cotations[5] = 'NV';
    mockInvoke({ evaluation_list_for_travailleur: () => [evaluation({ id: 3, items: items(cotations) })] });
    renderWithProviders(<EvaluationHistorique travailleur={travailleur} />);

    expect((await resultatAffiche()).badge).toBe('Non habilité au poste : 2 items à acquérir');
  });

  it('badge_aucuneEvaluationTerminee_nonEvalue', async () => {
    mockInvoke({ evaluation_list_for_travailleur: () => [evaluation({ id: 3, brouillon: true, items: items(['A']) })] });
    renderWithProviders(<EvaluationHistorique travailleur={travailleur} />);

    await screen.findByRole('button', { name: "Modifier l'évaluation du 10/02/2026" });
    expect(screen.getByText('Non évalué')).toBeInTheDocument();
    expect(screen.queryByText(/^Dernière évaluation le/)).not.toBeInTheDocument();
  });

  it('badge_brouillonPlusRecent_ignoreAuProfitDeLaDerniereTerminee', async () => {
    const cotations = ITEMS_GRILLE.map((): Cotation => 'A');
    cotations[0] = 'N';
    mockInvoke({
      evaluation_list_for_travailleur: () => [
        evaluation({ id: 4, date_evaluation: '2026-03-01', brouillon: true, items: items(['A']) }),
        evaluation({ id: 3, items: items(cotations) }),
      ],
    });
    renderWithProviders(<EvaluationHistorique travailleur={travailleur} />);

    expect(await resultatAffiche()).toEqual({
      badge: 'Non habilité au poste : 1 item à acquérir',
      date: 'Dernière évaluation le 10/02/2026',
    });
  });
});
