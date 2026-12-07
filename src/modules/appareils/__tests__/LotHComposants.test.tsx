import { describe, it, expect, vi, beforeEach } from 'vitest';
import userEvent from '@testing-library/user-event';
import { invoke } from '@tauri-apps/api/core';
import { renderWithProviders, screen, waitFor, within } from '../../../test/test-utils';
import RapportPdf, { rapportDe, typeDocumentRapport } from '../RapportPdf';
import { ArFaitModal } from '../ArFaitModal';
import MaintenancesOnglet, { plusRecente } from '../MaintenancesOnglet';
import { PanneModal, validatePanne } from '../MaintenanceModals';
import type { Document, Panne } from '../../../types/domain';

vi.mock('sonner', () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

const calls = (cmd: string) => vi.mocked(invoke).mock.calls.filter(([c]) => c === cmd);

function doc(over: Partial<Document>): Document {
  return { id: 1, entity_type: 'panne', entity_id: 5, type_document: 'bon_intervention', nom_fichier: 'bon.pdf', chemin_relatif: 'x', uploaded_at: '2025-01-01 10:00:00', ...over };
}
function panne(over: Partial<Panne>): Panne {
  return { id: 5, appareil_id: 1, type_panne: 'Défaut du générateur', date_panne: '2025-03-10', constat: 'Arrêt', created_at: '', ...over };
}

beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(invoke).mockImplementation(async () => null);
});

describe('RapportPdf helpers', () => {
  it('typeDocumentRapport_panne_bonIntervention', () => {
    expect(typeDocumentRapport('panne')).toBe('bon_intervention');
    expect(typeDocumentRapport('verification')).toBe('rapport');
  });

  it('rapportDe_picksLatestMatchingTypeAndEntity', () => {
    const docs = [
      doc({ id: 1, uploaded_at: '2025-01-01' }),
      doc({ id: 2, uploaded_at: '2025-02-01' }),
      doc({ id: 3, uploaded_at: '2025-03-01', type_document: 'rapport' }),
      doc({ id: 4, uploaded_at: '2025-04-01', entity_id: 6 }),
    ];
    expect(rapportDe(docs, 'panne', 5)?.id).toBe(2);
  });

  it('rapportDe_sameUploadDate_highestIdWins_andNewListRebuildsIndex', () => {
    const docs = [doc({ id: 7, uploaded_at: '2025-01-01' }), doc({ id: 9, uploaded_at: '2025-01-01' }), doc({ id: 8, uploaded_at: '2025-01-01' })];
    expect(rapportDe(docs, 'panne', 5)?.id).toBe(9);
    expect(rapportDe(docs, 'panne', 99)).toBeNull();
    expect(rapportDe(docs, 'verification', 5)).toBeNull();
    // Nouvelle liste (après un rafraîchissement) : nouvel index, pas de résultat périmé.
    const apres = [...docs, doc({ id: 10, uploaded_at: '2025-06-01' })];
    expect(rapportDe(apres, 'panne', 5)?.id).toBe(10);
    expect(rapportDe(docs, 'panne', 5)?.id).toBe(9);
  });
});

describe('RapportPdf', () => {
  it('RapportPdf_noDocument_rapportManquantAndJoindreCallsPickAndUpload', async () => {
    const user = userEvent.setup();
    renderWithProviders(<RapportPdf entite="verification" entiteId={7} documents={[]} libelle="VT externe du 10/03/2025" />);
    expect(screen.getByText('Rapport manquant')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Joindre le PDF — VT externe du 10/03/2025' }));
    await waitFor(() => expect(calls('document_pick_and_upload')).toHaveLength(1));
    expect(calls('document_pick_and_upload')[0][1]).toEqual({ entityType: 'verification', entityId: 7, typeDocument: 'rapport', replaceDocumentId: null });
  });

  it('RapportPdf_document_openAndSaveAs', async () => {
    const user = userEvent.setup();
    renderWithProviders(<RapportPdf entite="panne" entiteId={5} documents={[doc({ id: 9 })]} libelle="Panne" />);
    await user.click(screen.getByRole('button', { name: 'Ouvrir le PDF — Panne' }));
    await user.click(screen.getByRole('button', { name: 'Enregistrer sous — Panne' }));
    await waitFor(() => expect(calls('document_save_as')).toEqual([['document_save_as', { id: 9 }]]));
    expect(calls('document_open')).toEqual([['document_open', { id: 9 }]]);
  });

  it('RapportPdf_document_replacePassesReplaceId', async () => {
    const user = userEvent.setup();
    renderWithProviders(<RapportPdf entite="panne" entiteId={5} documents={[doc({ id: 9 })]} libelle="Panne" />);
    await user.click(screen.getByRole('button', { name: 'Remplacer le PDF — Panne' }));
    await waitFor(() => expect(calls('document_pick_and_upload')[0]?.[1]).toMatchObject({ replaceDocumentId: 9, typeDocument: 'bon_intervention' }));
  });

  it('RapportPdf_document_removeRequiresConfirmation', async () => {
    const user = userEvent.setup();
    renderWithProviders(<RapportPdf entite="panne" entiteId={5} documents={[doc({ id: 9 })]} libelle="Panne" />);
    await user.click(screen.getByRole('button', { name: 'Retirer le PDF — Panne' }));
    expect(calls('document_delete')).toHaveLength(0);
    await user.click(screen.getByRole('button', { name: 'Confirmer le retrait du PDF — Panne' }));
    await waitFor(() => expect(calls('document_delete')).toHaveLength(1));
  });
});

describe('ArFaitModal', () => {
  it('ArFaitModal_submit_callsArFaitWithTrimmedComment', async () => {
    const user = userEvent.setup();
    const onClose = vi.fn();
    renderWithProviders(<ArFaitModal itemId={50} depuis="2025-03-10" libelle="Affichages" onClose={onClose} />);
    await user.type(screen.getByLabelText(/Commentaire/), '  Panneau posé  ');
    await user.click(screen.getByRole('button', { name: 'Marquer comme fait' }));
    await waitFor(() => expect(onClose).toHaveBeenCalled());
    expect(calls('vt_interne_ar_fait')[0][1]).toMatchObject({ itemId: 50, commentaire: 'Panneau posé' });
  });

  it('ArFaitModal_emptyComment_sendsNull', async () => {
    const user = userEvent.setup();
    renderWithProviders(<ArFaitModal itemId={50} depuis="2025-03-10" libelle="Affichages" onClose={vi.fn()} />);
    await user.click(screen.getByRole('button', { name: 'Marquer comme fait' }));
    await waitFor(() => expect(calls('vt_interne_ar_fait')).toHaveLength(1));
    expect(calls('vt_interne_ar_fait')[0][1]).toMatchObject({ commentaire: null });
  });
});

describe('RapportPdf lectureSeule (historique, lot R)', () => {
  it('RapportPdf_lectureSeule_openAndSaveAsOnly', async () => {
    const user = userEvent.setup();
    vi.mocked(invoke).mockResolvedValue(true);
    const d = doc({ id: 4, entity_type: 'verification', entity_id: 7, type_document: 'rapport', nom_fichier: 'vt.pdf' });
    renderWithProviders(<RapportPdf entite="verification" entiteId={7} documents={[d]} libelle="VT du 10/03/2025" lectureSeule />);
    expect(screen.getByText('vt.pdf')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: /Remplacer|Retirer|Joindre/ })).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Ouvrir le PDF — VT du 10/03/2025' }));
    await waitFor(() => expect(calls('document_open')).toHaveLength(1));
    await user.click(screen.getByRole('button', { name: 'Enregistrer sous — VT du 10/03/2025' }));
    await waitFor(() => expect(calls('document_save_as')).toHaveLength(1));
    await waitFor(() => expect(screen.getByRole('button', { name: 'Enregistrer sous — VT du 10/03/2025' })).toBeEnabled());
  });

  it('RapportPdf_lectureSeule_noDocument_badgeOnly', () => {
    renderWithProviders(<RapportPdf entite="panne" entiteId={7} documents={[]} libelle="Panne" lectureSeule />);
    expect(screen.getByText("Bon d'intervention manquant")).toBeInTheDocument();
    expect(screen.queryByRole('button')).toBeNull();
  });
});

describe('MaintenancesOnglet', () => {
  it('MaintenancesOnglet_showsOnlyLatestPanne_withLinkToHistorique', () => {
    // Décision du 07/12/2026 : la carte ne montre que la dernière panne, le reste est dans
    // l'onglet « Historique » (lien « Voir tout l'historique »).
    renderWithProviders(
      <MaintenancesOnglet
        appareilId={1}
        pannes={[panne({ id: 5, date_panne: '2025-01-02', type_panne: 'Ancienne' }), panne({ id: 6, date_panne: '2025-05-02', type_panne: 'Récente' })]}
        preventives={[]}
        documents={[]}
      />,
    );
    const carte = screen.getByLabelText('Pannes');
    expect(within(carte).getByText('Récente')).toBeInTheDocument();
    expect(within(carte).queryByText('Ancienne')).toBeNull();
    expect(within(carte).getAllByText("Bon d'intervention manquant")).toHaveLength(1);
    const lien = within(carte).getByTestId('lien-historique');
    expect(lien).toHaveAttribute('href', '/appareils/1?onglet=historique');
    expect(lien).toHaveTextContent("Voir tout l'historique (1 plus ancienne)");
  });

  it('MaintenancesOnglet_showsOnlyLatestPreventive', () => {
    renderWithProviders(
      <MaintenancesOnglet
        appareilId={1}
        pannes={[]}
        preventives={[
          { id: 1, appareil_id: 1, date_maintenance: '2024-03-01', constat: null, intervenant: 'Ancien', created_at: '' },
          { id: 2, appareil_id: 1, date_maintenance: '2025-03-01', constat: null, intervenant: 'Récent', created_at: '' },
          { id: 3, appareil_id: 1, date_maintenance: '2023-03-01', constat: null, intervenant: 'Très ancien', created_at: '' },
        ]}
        documents={[]}
      />,
    );
    const carte = screen.getByLabelText('Maintenances préventives');
    expect(within(carte).getByText('Récent')).toBeInTheDocument();
    expect(within(carte).queryByText('Ancien')).toBeNull();
    expect(within(carte).getByTestId('lien-historique')).toHaveTextContent('(2 plus anciennes)');
    // Aucune panne : pas de lien sur la carte vide.
    expect(within(screen.getByLabelText('Pannes')).queryByTestId('lien-historique')).toBeNull();
  });

  it('MaintenancesOnglet_illegibleDate_neverWinsOverReadableDate (revue data-integrity cycle 1)', () => {
    // Une date restée illisible après conversion (« x ») passait devant toutes les dates ISO
    // (tri de chaînes) : la carte montrait une autre « dernière » que l'onglet « Historique ».
    renderWithProviders(
      <MaintenancesOnglet
        appareilId={1}
        pannes={[panne({ id: 9, date_panne: 'x', type_panne: 'Illisible' }), panne({ id: 5, date_panne: '2025-05-02', type_panne: 'Lisible' })]}
        preventives={[]}
        documents={[]}
      />,
    );
    const carte = screen.getByLabelText('Pannes');
    expect(within(carte).getByText('Lisible')).toBeInTheDocument();
    expect(within(carte).queryByText('Illisible')).toBeNull();
  });

  it('plusRecente_sameDay_highestIdWins_andEmptyIsUndefined', () => {
    const liste = [panne({ id: 5, date_panne: '2025-05-02' }), panne({ id: 7, date_panne: '2025-05-02' }), panne({ id: 6, date_panne: '2024-12-31' })];
    expect(plusRecente(liste, p => p.date_panne)?.id).toBe(7);
    expect(plusRecente([], (p: Panne) => p.date_panne)).toBeUndefined();
  });
});

describe('PanneModal', () => {
  it('PanneModal_dateLabel_isDateDeLaReparation', () => {
    // Décision du 07/12/2026 : libellé seulement (colonne date_panne et clés JSON inchangées).
    vi.mocked(invoke).mockResolvedValue([]);
    renderWithProviders(<PanneModal appareilId={1} onClose={vi.fn()} />);
    expect(screen.getByLabelText(/Date de la réparation/)).toBeInTheDocument();
    expect(screen.queryByText(/Date de la panne/)).toBeNull();
    expect(validatePanne({ typePanne: 'Tube', datePanne: '', constat: 'x' }).datePanne).toMatch(/^La date de la réparation/);
  });

  it('PanneModal_typeSuggestions_deduplicatedInDatalist', async () => {
    vi.mocked(invoke).mockImplementation(async (cmd: string) =>
      cmd === 'panne_list' ? [panne({ id: 1, type_panne: 'Tube' }), panne({ id: 2, type_panne: ' tube ' }), panne({ id: 3, type_panne: 'Arc' })] : null);
    renderWithProviders(<PanneModal appareilId={1} onClose={vi.fn()} />);
    await waitFor(() => expect(document.querySelectorAll('#panne-types option')).toHaveLength(2));
    const valeurs = [...document.querySelectorAll('#panne-types option')].map(o => o.getAttribute('value'));
    expect(valeurs).toEqual(['Arc', 'Tube']);
  });
});
