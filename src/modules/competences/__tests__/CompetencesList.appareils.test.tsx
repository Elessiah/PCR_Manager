import { describe, it, expect, vi, beforeEach } from 'vitest';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import { within } from '@testing-library/react';
import { invoke } from '@tauri-apps/api/core';
import userEvent from '@testing-library/user-event';
import CompetencesList, { appareilsRequis, designationsAppareils, diffAppareils } from '../CompetencesList';
import type { Appareil, AppareilCompetenceLink, CompetenceRef } from '../../../types/domain';

const ref = (id: number, libelle: string, propre_appareil: number): CompetenceRef => ({
  id, libelle, ordre: id, description: null, propre_appareil, duree_validite_mois: null, duree_alerte_mois: 0,
});

const appareil = (id: number, designation: string) => ({ id, designation, etablissement_id: 1 }) as Appareil;

const COMPETENCES = [ref(1, 'Mise sous tension', 1), ref(2, 'Réglage collimateur', 1), ref(3, 'Culture radioprotection', 0)];
const APPAREILS = [appareil(10, 'Scanner'), appareil(11, 'Arceau')];

function setup(links: AppareilCompetenceLink[], extra: Record<string, (args: Record<string, unknown>) => unknown> = {}) {
  vi.mocked(invoke).mockImplementation(async (cmd: string, args?: unknown) => {
    if (extra[cmd]) return extra[cmd](args as Record<string, unknown>);
    switch (cmd) {
      case 'competence_list': return COMPETENCES;
      case 'appareil_list': return APPAREILS;
      case 'appareil_competence_links': return links;
      case 'competence_ref_create': return ref(99, 'Nouvelle', 1);
      default: return undefined;
    }
  });
}

const calls = (cmd: string) => vi.mocked(invoke).mock.calls.filter(c => c[0] === cmd).map(c => c[1]);

async function openEdit(libelle: string) {
  const user = userEvent.setup();
  renderWithProviders(<CompetencesList />, { route: '/competences' });
  const row = (await screen.findByText(libelle)).closest('tr')!;
  await user.click(within(row).getByRole('button', { name: /Éditer/ }));
  await screen.findByText('Appareils concernés');
  return user;
}

const appareilBox = (designation: string) =>
  within(screen.getByRole('group', { name: 'Appareils concernés' })).getByRole('checkbox', { name: designation });

describe('helpers des appareils concernés', () => {
  it('appareilsRequis_plusieursCompetences_garderLesAppareilsDeLaCompetence', () => {
    const links = [{ appareil_id: 10, competence_ref_id: 1 }, { appareil_id: 11, competence_ref_id: 2 }, { appareil_id: 11, competence_ref_id: 1 }];
    expect(appareilsRequis(links, 1)).toEqual([10, 11]);
  });

  it('diffAppareils_ajoutsEtRetraits_retourneLesDeuxListes', () => {
    expect(diffAppareils([10, 11], [11, 12])).toEqual({ added: [12], removed: [10] });
  });

  it('designationsAppareils_idsInconnus_ignoresEtTriAlphabetique', () => {
    expect(designationsAppareils(APPAREILS, [10, 11, 404])).toEqual(['Arceau', 'Scanner']);
  });
});

describe('CompetencesList — appareils concernés', () => {
  beforeEach(() => { vi.mocked(invoke).mockReset(); });

  it('liste_competenceParAppareilLiee_afficheLesAppareils', async () => {
    setup([{ appareil_id: 10, competence_ref_id: 1 }, { appareil_id: 11, competence_ref_id: 1 }]);
    renderWithProviders(<CompetencesList />, { route: '/competences' });
    expect(await screen.findByText('Appareils : Arceau, Scanner')).toBeInTheDocument();
  });

  it('liste_competenceParAppareilSansLien_avertitAucunAppareil', async () => {
    setup([{ appareil_id: 10, competence_ref_id: 1 }]);
    renderWithProviders(<CompetencesList />, { route: '/competences' });
    const row = (await screen.findByText('Réglage collimateur')).closest('tr')!;
    expect(await within(row).findByText('Aucun appareil : exigée pour aucun travailleur')).toBeInTheDocument();
  });

  it('liste_competenceGenerale_naffichePasDAppareils', async () => {
    setup([]);
    renderWithProviders(<CompetencesList />, { route: '/competences' });
    const row = (await screen.findByText('Culture radioprotection')).closest('tr')!;
    await screen.findAllByText('Aucun appareil : exigée pour aucun travailleur');
    expect(within(row).queryByText(/Appareils :|Aucun appareil/)).not.toBeInTheDocument();
  });

  it('modale_cocherUnAppareil_ajouteLeLienApresLaMiseAJour', async () => {
    setup([]);
    const user = await openEdit('Mise sous tension');
    await waitFor(() => expect(appareilBox('Scanner')).toBeEnabled());
    await user.click(appareilBox('Scanner'));
    await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
    await waitFor(() => expect(calls('appareil_competence_update_links')).toEqual([{ competenceRefId: 1, ajouts: [10], retraits: [] }]));
    const order = vi.mocked(invoke).mock.calls.map(c => c[0]);
    expect(order.indexOf('competence_ref_update')).toBeLessThan(order.indexOf('appareil_competence_update_links'));
  });

  it('modale_decocherUnAppareilLie_avertitPuisRetireLeLien', async () => {
    setup([{ appareil_id: 11, competence_ref_id: 1 }]);
    const user = await openEdit('Mise sous tension');
    await waitFor(() => expect(appareilBox('Arceau')).toBeChecked());
    await user.click(appareilBox('Arceau'));
    expect(screen.getByRole('alert')).toHaveTextContent('travailleurs sur Arceau seront supprimées');
    await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
    // Première validation : rien n'est supprimé tant que l'utilisateur n'a pas confirmé.
    expect(calls('competence_ref_update')).toEqual([]);
    expect(calls('appareil_competence_update_links')).toEqual([]);
    await user.click(screen.getByRole('button', { name: 'Confirmer la suppression des validations' }));
    await waitFor(() => expect(calls('appareil_competence_update_links')).toEqual([{ competenceRefId: 1, ajouts: [], retraits: [11] }]));
  });

  it('modale_confirmationSuppression_reinitialiseeSiOnRecocheLAppareil', async () => {
    setup([{ appareil_id: 11, competence_ref_id: 1 }]);
    const user = await openEdit('Mise sous tension');
    await waitFor(() => expect(appareilBox('Arceau')).toBeChecked());
    await user.click(appareilBox('Arceau'));
    await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
    expect(screen.getByRole('button', { name: 'Confirmer la suppression des validations' })).toBeInTheDocument();
    await user.click(appareilBox('Arceau'));
    expect(screen.getByRole('button', { name: 'Enregistrer' })).toBeInTheDocument();
  });

  it('modale_ctrlN_neRemplacePasLeDialogueOuvert', async () => {
    setup([{ appareil_id: 11, competence_ref_id: 1 }]);
    const user = await openEdit('Mise sous tension');
    await user.keyboard('{Control>}n{/Control}');
    expect(screen.getByRole('dialog', { name: 'Modifier la compétence' })).toBeInTheDocument();
    expect(screen.queryByText('Ajouter une compétence', { selector: 'h2' })).not.toBeInTheDocument();
  });

  it('page_boutonsDeLigne_ontUnNomAccessibleParCompetence', async () => {
    setup([]);
    renderWithProviders(<CompetencesList />, { route: '/competences' });
    expect(await screen.findByRole('button', { name: 'Éditer Mise sous tension' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Supprimer Réglage collimateur' })).toBeInTheDocument();
  });

  it('suppression_dialogueNomme_etFocusPieges', async () => {
    setup([]);
    const user = userEvent.setup();
    renderWithProviders(<CompetencesList />, { route: '/competences' });
    await user.click(await screen.findByRole('button', { name: 'Supprimer Mise sous tension' }));
    const dialog = screen.getByRole('dialog', { name: 'Supprimer la compétence ?' });
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    const annuler = within(dialog).getByRole('button', { name: 'Annuler' });
    const supprimer = within(dialog).getByRole('button', { name: 'Supprimer' });
    supprimer.focus();
    await user.tab();
    expect(annuler).toHaveFocus();
    await user.tab({ shift: true });
    expect(supprimer).toHaveFocus();
  });

  it('modale_creationAvecAppareil_creePuisLieAvecLeNouvelId', async () => {
    setup([]);
    const user = userEvent.setup();
    renderWithProviders(<CompetencesList />, { route: '/competences' });
    await user.click(await screen.findByRole('button', { name: /Ajouter une compétence/ }));
    await user.type(screen.getByLabelText(/Libellé/), 'Nouvelle');
    await user.click(screen.getByLabelText(/Durée de validité permanente/));
    await waitFor(() => expect(appareilBox('Arceau')).toBeEnabled());
    await user.click(appareilBox('Arceau'));
    await user.click(screen.getByRole('button', { name: 'Ajouter' }));
    await waitFor(() => expect(calls('appareil_competence_update_links')).toEqual([{ competenceRefId: 99, ajouts: [11], retraits: [] }]));
  });

  it('modale_lienEnEchecPuisReessai_metAJourSansRecreer', async () => {
    let echecs = 1;
    setup([], {
      appareil_competence_update_links: () => (echecs-- > 0 ? Promise.reject('database is locked') : undefined),
    });
    const user = userEvent.setup();
    renderWithProviders(<CompetencesList />, { route: '/competences' });
    await user.click(await screen.findByRole('button', { name: /Ajouter une compétence/ }));
    await user.type(screen.getByLabelText(/Libellé/), 'Nouvelle');
    await user.click(screen.getByLabelText(/Durée de validité permanente/));
    await waitFor(() => expect(appareilBox('Scanner')).toBeEnabled());
    await user.click(appareilBox('Scanner'));
    await user.click(screen.getByRole('button', { name: 'Ajouter' }));
    // La compétence est créée : l'échec porte sur l'enregistrement des appareils.
    expect(await screen.findByText(/Impossible d'enregistrer la compétence/)).toBeInTheDocument();

    await user.click(screen.getByRole('button', { name: 'Ajouter' }));

    await waitFor(() => expect(calls('appareil_competence_update_links')).toHaveLength(2));
    expect(calls('competence_ref_create')).toHaveLength(1);
    expect(calls('competence_ref_update')).toEqual([expect.objectContaining({ id: 99 })]);
  });

  it('modale_proprAppareilDecochePuisRecoche_oublieLaSelection', async () => {
    setup([{ appareil_id: 11, competence_ref_id: 1 }]);
    const user = await openEdit('Mise sous tension');
    await waitFor(() => expect(appareilBox('Arceau')).toBeChecked());
    await user.click(appareilBox('Arceau'));
    await user.click(screen.getByLabelText(/Propre à l'appareil/));
    await user.click(screen.getByLabelText(/Propre à l'appareil/));
    expect(appareilBox('Arceau')).toBeChecked();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });

  it('modale_cacheSansUnLienExistant_neRetireJamaisUnLienNonAffiche', async () => {
    // Le cache ne connaît pas le lien Scanner (ajouté ailleurs) : enregistrer sans rien changer
    // ne doit rien retirer, puisque ce retrait n'a été ni affiché ni confirmé.
    let lectures = 0;
    setup([], {
      appareil_competence_links: () => (lectures++ === 0 ? [] : [{ appareil_id: 10, competence_ref_id: 1 }]),
    });
    const user = await openEdit('Mise sous tension');
    await waitFor(() => expect(appareilBox('Scanner')).toBeEnabled());
    await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
    await waitFor(() => expect(calls('competence_ref_update')).toHaveLength(1));
    await waitFor(() => expect(screen.queryByText('Modifier la compétence')).not.toBeInTheDocument());
    expect(calls('appareil_competence_update_links')).toEqual([]);
  });

  it('modale_ajoutEtRetrait_unSeulAppelAtomique', async () => {
    setup([{ appareil_id: 11, competence_ref_id: 1 }]);
    const user = await openEdit('Mise sous tension');
    await waitFor(() => expect(appareilBox('Arceau')).toBeChecked());
    await user.click(appareilBox('Arceau'));
    await user.click(appareilBox('Scanner'));
    await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
    await user.click(screen.getByRole('button', { name: 'Confirmer la suppression des validations' }));
    await waitFor(() => expect(calls('appareil_competence_update_links')).toEqual([{ competenceRefId: 1, ajouts: [10], retraits: [11] }]));
    expect(calls('appareil_competence_add')).toEqual([]);
    expect(calls('appareil_competence_remove')).toEqual([]);
  });

  it('modale_proprAppareilDecoche_neModifiePasLesLiens', async () => {
    setup([{ appareil_id: 11, competence_ref_id: 1 }]);
    const user = await openEdit('Mise sous tension');
    await waitFor(() => expect(appareilBox('Arceau')).toBeChecked());
    await user.click(screen.getByLabelText(/Propre à l'appareil/));
    expect(screen.queryByText('Appareils concernés')).not.toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
    await waitFor(() => expect(calls('competence_ref_update')).toHaveLength(1));
    expect(calls('appareil_competence_update_links')).toEqual([]);
  });
});

describe('CompetencesList — focus des dialogues', () => {
  it('suppression_fermeture_rendLeFocusAuBoutonDeclencheur', async () => {
    setup([]);
    const user = userEvent.setup();
    renderWithProviders(<CompetencesList />, { route: '/competences' });
    const declencheur = await screen.findByRole('button', { name: 'Supprimer Mise sous tension' });
    await user.click(declencheur);
    await user.click(screen.getByRole('button', { name: 'Annuler' }));
    await waitFor(() => expect(declencheur).toHaveFocus());
  });
});
