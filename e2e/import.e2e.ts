/**
 * E2E : import chiffré (tableau de bord › Données › Importer).
 *
 *  - envoi sans fichier ni code → message sous chacun des deux champs ;
 *  - code contenant un caractère interdit (« O ») → message dédié ;
 *  - ancien code de 10 caractères → accepté (la longueur n'est jamais refusée, le
 *    déchiffrement décide) ;
 *  - Échap / Fermer ferme la modale.
 */
import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import type { Page } from 'puppeteer';
import {
  clickButton,
  waitForFieldValue,
  fill,
  goto,
  openSession,
  waitForFieldError,
  waitForNoFieldError,
  waitForModalClosed,
  waitForModalOpen,
  waitForText,
  type Session,
} from './helpers';

const FILE_LABEL = "Fichier d'export (.pcrexp)";
const CODE_LABEL = "Code d'export (16 caractères)";

async function openImport(page: Page) {
  await clickButton(page, 'Données', { exact: true });
  await clickButton(page, 'Importer (chiffré)');
  await waitForModalOpen(page);
  await waitForText(page, 'Importer les données');
}

describe('Import chiffré — validation du formulaire (E2E)', { timeout: 180_000 }, () => {
  let s: Session;
  let page: Page;

  beforeAll(async () => {
    s = await openSession();
    page = s.page;
    await goto(page, '/');
    await waitForText(page, 'Échéances prioritaires');
  }, 90_000);

  afterAll(async () => {
    await s?.close();
  });

  it('sans fichier ni code → messages sous les deux champs', async () => {
    await openImport(page);
    await clickButton(page, 'Importer', { exact: true });
    await waitForFieldError(page, FILE_LABEL, "Choisissez le fichier d'export");
    await waitForFieldError(page, CODE_LABEL, 'Saisissez le code de 16 caractères');
    // Toujours ouverte.
    await waitForText(page, 'Importer les données');
  });

  it('code avec un « O » → message sur les caractères interdits', async () => {
    await fill(page, CODE_LABEL, 'ab3ko7xq2mpr9tw4');
    // Majuscules + tirets automatiques, par groupes de 4.
    await waitForFieldValue(page, CODE_LABEL, 'AB3K-O7XQ-2MPR-9TW4');
    const err = await waitForFieldError(page, CODE_LABEL, 'ne contient jamais les caractères 0, O, 1, I ni L');
    expect(err).not.toContain('Saisissez');
  });

  it('ancien code de 10 caractères → accepté, sans message sur sa longueur', async () => {
    await fill(page, CODE_LABEL, 'AB3KD-7XQ2M');
    await waitForFieldValue(page, CODE_LABEL, 'AB3K-D7XQ-2M');
    await waitForNoFieldError(page, CODE_LABEL);
    // Le message « fichier » reste affiché tant qu'aucun fichier n'est choisi.
    await waitForFieldError(page, FILE_LABEL, "Choisissez le fichier d'export");
  });

  it('Échap ferme la modale', async () => {
    await page.keyboard.press('Escape');
    await waitForModalClosed(page);
  });
});
