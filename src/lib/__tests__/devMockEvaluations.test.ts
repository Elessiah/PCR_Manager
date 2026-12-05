import { describe, it, expect } from 'vitest';
import { devMockInvoke } from '../__mocks__/dev-data';
import { dimensionsImage } from '../__mocks__/evaluationMock';
import { ITEMS_GRILLE } from '../evaluationGrille';
import type { Evaluation, EvaluationResume, HabilitationStatus, LogoEtablissement } from '../../types/domain';

// Le store du mock est partagé par le fichier : chaque test crée son propre travailleur.

const tousA = () => ITEMS_GRILLE.map((i) => ({ code: i.code, cotation: 'A' }));
const unE = () => ITEMS_GRILLE.map((i, k) => ({ code: i.code, cotation: k === 0 ? 'E' : 'A' }));

const nouveauTravailleur = (nom: string) =>
  devMockInvoke<number>('travailleur_create', { etablissementId: 1, nom, prenom: 'Test' });

const creer = (travailleurId: number, dateEvaluation: string, items: unknown, brouillon = false) =>
  devMockInvoke<Evaluation>('evaluation_create', { travailleurId, dateEvaluation, items, brouillon });

describe('dev mock — évaluation des compétences (parité evaluation.rs)', () => {
  it('evaluationCreate_dateVide_refusee', async () => {
    const t = await nouveauTravailleur('EvalA');
    await expect(creer(t, ' ', tousA())).rejects.toContain("La date de l'évaluation est obligatoire.");
  });

  it('evaluationCreate_dateInvalide_refusee', async () => {
    const t = await nouveauTravailleur('EvalB');
    await expect(creer(t, '2026-02-30', tousA())).rejects.toContain("La date de l'évaluation est invalide.");
  });

  it('evaluationCreate_dateFuture_refusee', async () => {
    const t = await nouveauTravailleur('EvalC');
    await expect(creer(t, '2999-01-01', tousA())).rejects.toContain('ne peut pas être dans le futur');
  });

  it('evaluationCreate_itemInconnu_refuseGrilleChangee', async () => {
    const t = await nouveauTravailleur('EvalD');
    await expect(creer(t, '2026-01-10', [{ code: 'inconnu', cotation: 'A' }], true)).rejects.toContain('La grille a changé');
  });

  it('evaluationCreate_cotationInvalide_refusee', async () => {
    const t = await nouveauTravailleur('EvalE');
    await expect(creer(t, '2026-01-10', [{ code: 'epi', cotation: 'X' }], true)).rejects.toContain('Cotation invalide pour « Porter les EPI »');
  });

  it('evaluationCreate_itemCoteDeuxFois_refuse', async () => {
    const t = await nouveauTravailleur('EvalF');
    await expect(creer(t, '2026-01-10', [{ code: 'epi', cotation: 'A' }, { code: 'epi', cotation: 'E' }], true))
      .rejects.toContain('est coté deux fois');
  });

  it('evaluationCreate_grilleIncompleteNonBrouillon_refuseAvecLeNombreManquant', async () => {
    const t = await nouveauTravailleur('EvalG');
    await expect(creer(t, '2026-01-10', tousA().slice(1))).rejects.toContain('(1 item sans cotation)');
  });

  it('evaluationCreate_grilleIncompleteBrouillon_enregistree', async () => {
    const t = await nouveauTravailleur('EvalH');
    const ev = await creer(t, '2026-01-10', tousA().slice(0, 5), true);
    expect(ev.brouillon).toBe(true);
    expect(ev.items).toHaveLength(5);
  });

  it('evaluationCreate_memeTravailleurMemeDate_refuseeDatePrise', async () => {
    const t = await nouveauTravailleur('EvalI');
    await creer(t, '2026-01-10', tousA());
    await expect(creer(t, '2026-01-10', tousA())).rejects.toContain('existe déjà à cette date');
  });

  it('evaluationCreate_travailleurInexistant_refusee', async () => {
    await expect(creer(987654, '2026-01-10', tousA())).rejects.toContain("le travailleur n'existe plus");
  });

  it('evaluationUpdate_versUneDateDejaPrise_refusee', async () => {
    const t = await nouveauTravailleur('EvalJ');
    await creer(t, '2026-01-10', tousA());
    const autre = await creer(t, '2026-01-11', tousA());
    await expect(devMockInvoke('evaluation_update', { id: autre.id, dateEvaluation: '2026-01-10', items: tousA(), brouillon: false }))
      .rejects.toContain('existe déjà à cette date');
  });

  it('evaluationUpdate_evaluationInexistante_refusee', async () => {
    await expect(devMockInvoke('evaluation_update', { id: 987654, dateEvaluation: '2026-01-10', items: tousA(), brouillon: false }))
      .rejects.toContain("cette évaluation n'existe plus");
  });

  it('evaluationUpdate_brouillonTermine_cotationsRemplacees', async () => {
    const t = await nouveauTravailleur('EvalK');
    const ev = await creer(t, '2026-01-10', tousA().slice(0, 2), true);

    const maj = await devMockInvoke<Evaluation>('evaluation_update', { id: ev.id, dateEvaluation: '2026-01-12', items: unE(), brouillon: false });

    expect(maj.brouillon).toBe(false);
    expect(maj.date_evaluation).toBe('2026-01-12');
    expect(maj.items).toHaveLength(14);
  });

  it('evaluationDelete_evaluationInexistante_refusee', async () => {
    await expect(devMockInvoke('evaluation_delete', { id: 987654 })).rejects.toContain("Impossible de supprimer l'évaluation");
  });

  it('evaluationDelete_evaluationExistante_retireeDeLHistorique', async () => {
    const t = await nouveauTravailleur('EvalL');
    const ev = await creer(t, '2026-01-10', tousA());

    await devMockInvoke('evaluation_delete', { id: ev.id });

    expect(await devMockInvoke<Evaluation[]>('evaluation_list_for_travailleur', { travailleurId: t })).toEqual([]);
  });

  it('evaluationList_plusieursDates_plusRecenteEnPremier', async () => {
    const t = await nouveauTravailleur('EvalM');
    await creer(t, '2026-01-05', tousA());
    await creer(t, '2026-01-20', tousA());

    const liste = await devMockInvoke<Evaluation[]>('evaluation_list_for_travailleur', { travailleurId: t });

    expect(liste.map((e) => e.date_evaluation)).toEqual(['2026-01-20', '2026-01-05']);
  });

  it('evaluationDernieres_brouillonPlusRecent_ignore', async () => {
    const t = await nouveauTravailleur('EvalN');
    await creer(t, '2026-01-05', unE());
    await creer(t, '2026-01-20', tousA().slice(0, 3), true);

    const d = (await devMockInvoke<EvaluationResume[]>('evaluation_dernieres')).find((e) => e.travailleur_id === t);

    expect(d?.date_evaluation).toBe('2026-01-05');
    expect(d?.non_acquis).toEqual([ITEMS_GRILLE[0].libelle]);
  });

  it('habilitationCompute_appareilSansEvaluation_evaluationKo', async () => {
    const t = await nouveauTravailleur('EvalO');
    await devMockInvoke('travailleur_appareil_add', { travailleurId: t, appareilId: 1 });

    const s = await devMockInvoke<HabilitationStatus>('habilitation_compute', { travailleurId: t });

    expect(s.details.evaluation_ok).toBe(false);
  });

  it('habilitationCompute_appareilEtEvaluationTousA_evaluationOk', async () => {
    const t = await nouveauTravailleur('EvalP');
    await devMockInvoke('travailleur_appareil_add', { travailleurId: t, appareilId: 1 });
    await creer(t, '2026-01-05', tousA());

    const s = await devMockInvoke<HabilitationStatus>('habilitation_compute', { travailleurId: t });

    expect(s.details.evaluation_ok).toBe(true);
  });

  it('habilitationCompute_sansAppareil_evaluationNonExigee', async () => {
    const t = await nouveauTravailleur('EvalQ');
    const s = await devMockInvoke<HabilitationStatus>('habilitation_compute', { travailleurId: t });
    expect(s.details.evaluation_ok).toBe(true);
  });

  it('evaluationPdfEnregistrer_brouillon_refuse', async () => {
    const t = await nouveauTravailleur('EvalR');
    const ev = await creer(t, '2026-01-05', [], true);
    await expect(devMockInvoke('evaluation_pdf_enregistrer', { evaluationId: ev.id, nomFichier: 'x.pdf', fileB64: btoa('%PDF-1.3') }))
      .rejects.toContain("c'est un brouillon");
  });

  it('evaluationPdfEnregistrer_contenuNonPdf_refuse', async () => {
    const t = await nouveauTravailleur('EvalS');
    const ev = await creer(t, '2026-01-05', tousA());
    await expect(devMockInvoke('evaluation_pdf_enregistrer', { evaluationId: ev.id, nomFichier: 'x.pdf', fileB64: btoa('texte') }))
      .rejects.toContain("Le PDF de l'évaluation est invalide");
  });

  it('evaluationPdfEnregistrer_pdfTermine_enregistre', async () => {
    const t = await nouveauTravailleur('EvalT');
    const ev = await creer(t, '2026-01-05', tousA());
    expect(await devMockInvoke('evaluation_pdf_enregistrer', { evaluationId: ev.id, nomFichier: 'x.pdf', fileB64: btoa('%PDF-1.3') })).toBe(true);
  });
});

describe('dev mock — logo de l\'établissement', () => {
  // PNG 16 × 16 (signature + IHDR) ; JPEG 32 × 16 (SOI, APP0 de 16 octets, SOF0).
  const PNG = btoa('\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x10\0\0\0\x10');
  const JPEG = btoa('\xFF\xD8\xFF\xE0\0\x10' + '\0'.repeat(14) + '\xFF\xC0\0\x11\x08\0\x10\0\x20\x03');

  it('etablissementLogoSet_png_relisible', async () => {
    await devMockInvoke('etablissement_logo_set', { etablissementId: 1, fileB64: PNG });
    expect(await devMockInvoke<LogoEtablissement>('etablissement_logo_get', { etablissementId: 1 })).toEqual({ mime: 'image/png', base64: PNG });
  });

  it('etablissementLogoSet_jpeg_typeJpeg', async () => {
    await devMockInvoke('etablissement_logo_set', { etablissementId: 1, fileB64: JPEG });
    expect((await devMockInvoke<LogoEtablissement>('etablissement_logo_get', { etablissementId: 1 })).mime).toBe('image/jpeg');
  });

  it('etablissementLogoSet_contenuNonImage_refuse', async () => {
    await expect(devMockInvoke('etablissement_logo_set', { etablissementId: 1, fileB64: btoa('GIF89a') }))
      .rejects.toContain('Le logo doit être une image PNG ou JPEG');
  });

  it('etablissementLogoSet_plusDe512Ko_refuse', async () => {
    const gros = btoa('\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0\0\x10\0\0\0\x10' + 'x'.repeat(512 * 1024));
    await expect(devMockInvoke('etablissement_logo_set', { etablissementId: 1, fileB64: gros }))
      .rejects.toContain('Le logo est trop volumineux');
  });

  it('etablissementLogoSet_etablissementInexistant_refuse', async () => {
    await expect(devMockInvoke('etablissement_logo_set', { etablissementId: 987654, fileB64: PNG }))
      .rejects.toContain("l'établissement n'existe plus");
  });

  it('etablissementLogoDelete_logoPresent_retire', async () => {
    await devMockInvoke('etablissement_logo_set', { etablissementId: 1, fileB64: PNG });
    await devMockInvoke('etablissement_logo_delete', { etablissementId: 1 });
    expect(await devMockInvoke('etablissement_logo_get', { etablissementId: 1 })).toBeNull();
  });
});

describe('dev mock — dimensions du logo (parité dimensions_image)', () => {
  const pngBin = (l: string, h: string) => '\x89PNG\r\n\x1a\n\0\0\0\rIHDR' + l + h;
  // 30000 = 0x7530 ; 4000 = 0x0FA0 ; 4001 = 0x0FA1.
  const PNG_30000 = btoa(pngBin('\0\0\x75\x30', '\0\0\x75\x30'));

  it('dimensionsImage_pngAvecIhdr_renvoieLargeurHauteur', () => {
    expect(dimensionsImage(pngBin('\0\0\0\x10', '\0\0\0\x20'), 'image/png')).toEqual([16, 32]);
  });

  it('dimensionsImage_jpegApp0PuisSof0_renvoieLargeurHauteur', () => {
    const bin = '\xFF\xD8\xFF\xE0\0\x10' + '\0'.repeat(14) + '\xFF\xC0\0\x11\x08\0\x10\0\x20\x03';
    expect(dimensionsImage(bin, 'image/jpeg')).toEqual([32, 16]);
  });

  it('dimensionsImage_jpegRemplissageEtSof2_renvoieDimensions', () => {
    const bin = '\xFF\xD8\xFF\xE1\0\x04\0\0\xFF\xFF\xC2\0\x11\x08\x01\xE0\x02\x80\x03';
    expect(dimensionsImage(bin, 'image/jpeg')).toEqual([640, 480]);
  });

  it('dimensionsImage_pngSansIhdr_null', () => {
    expect(dimensionsImage('\x89PNG\r\n\x1a\n\0\0\0\rIDAT\0\0\0\x10\0\0\0\x10', 'image/png')).toBeNull();
  });

  it('dimensionsImage_pngTronque_null', () => {
    expect(dimensionsImage('\x89PNG\r\n\x1a\n\0\0\0\rIHDR\0\0', 'image/png')).toBeNull();
  });

  it('dimensionsImage_jpegFinSansSof_null', () => {
    expect(dimensionsImage('\xFF\xD8\xFF\xD9', 'image/jpeg')).toBeNull();
  });

  it('dimensionsImage_jpegLongueurSegmentInvalide_null', () => {
    expect(dimensionsImage('\xFF\xD8\xFF\xE0\0\x01', 'image/jpeg')).toBeNull();
  });

  it('dimensionsImage_jpegSegmentHorsDuFichier_null', () => {
    expect(dimensionsImage('\xFF\xD8\xFF\xE0\xFF\xFF', 'image/jpeg')).toBeNull();
  });

  it('etablissementLogoSet_pngDe30000px_refuseTropGrand', async () => {
    await expect(devMockInvoke('etablissement_logo_set', { etablissementId: 1, fileB64: PNG_30000 }))
      .rejects.toContain('Le logo est trop grand');
  });

  it('etablissementLogoSet_hauteur4001px_refuseTropGrand', async () => {
    await expect(devMockInvoke('etablissement_logo_set', { etablissementId: 1, fileB64: btoa(pngBin('\0\0\0\x10', '\0\0\x0F\xA1')) }))
      .rejects.toContain('Le logo est trop grand');
  });

  it('etablissementLogoSet_pngDe4000px_accepte', async () => {
    const png = btoa(pngBin('\0\0\x0F\xA0', '\0\0\x0F\xA0'));
    await devMockInvoke('etablissement_logo_set', { etablissementId: 1, fileB64: png });
    expect(await devMockInvoke<LogoEtablissement>('etablissement_logo_get', { etablissementId: 1 })).toEqual({ mime: 'image/png', base64: png });
  });

  it('etablissementLogoSet_largeurNulle_refuseInvalide', async () => {
    await expect(devMockInvoke('etablissement_logo_set', { etablissementId: 1, fileB64: btoa(pngBin('\0\0\0\0', '\0\0\0\x10')) }))
      .rejects.toContain('Le logo doit être une image PNG ou JPEG');
  });

  it('etablissementLogoSet_signaturePngSeule_refuseInvalide', async () => {
    await expect(devMockInvoke('etablissement_logo_set', { etablissementId: 1, fileB64: btoa('\x89PNG\r\n\x1a\n') }))
      .rejects.toContain('Le logo doit être une image PNG ou JPEG');
  });
});
