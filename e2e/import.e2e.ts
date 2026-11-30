/**
 * E2E : import chiffré (tableau de bord › Données › Importer).
 *
 *  - envoi sans fichier ni code → message sous chacun des deux champs ;
 *  - code contenant un caractère interdit (« O ») → message dédié ;
 *  - code trop court → nombre de caractères saisis ;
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
  waitForModalClosed,
  waitForModalOpen,
  waitForText,
  type Session,
} from './helpers';

const FILE_LABEL = "Fichier d'export (.pcrexp)";
const CODE_LABEL = "Code d'export (10 caractères)";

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
    await waitForFieldError(page, CODE_LABEL, 'Saisissez le code de 10 caractères');
    // Toujours ouverte.
    await waitForText(page, 'Importer les données');
  });

  it('code avec un « O » → message sur les caractères interdits', async () => {
    await fill(page, CODE_LABEL, 'ab3ko7xq2m');
    // Majuscules + tiret automatiques.
    await waitForFieldValue(page, CODE_LABEL, 'AB3KO-7XQ2M');
    const err = await waitForFieldError(page, CODE_LABEL, 'ne contient jamais les caractères 0, O, 1, I ni L');
    expect(err).not.toContain('Saisissez');
  });

  it('code trop court → nombre de caractères saisis', async () => {
    await fill(page, CODE_LABEL, 'AB3KD');
    await waitForFieldError(page, CODE_LABEL, '5 saisis');
    // Le message « fichier » reste affiché tant qu'aucun fichier n'est choisi.
    await waitForFieldError(page, FILE_LABEL, "Choisissez le fichier d'export");
  });

  it('Échap ferme la modale', async () => {
    await page.keyboard.press('Escape');
    await waitForModalClosed(page);
  });
});
