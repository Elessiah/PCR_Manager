/**
 * E2E : import d'une sauvegarde dont l'établissement diffère de celui du poste.
 *
 *  - même SIRET, autre nom : l'import demande où le placer (décision utilisateur du 08/12/2026) ;
 *    « Fusionner dans » l'établissement du poste, au clavier, puis « Continuer l'import » ;
 *  - l'analyse affiche l'étape « conflits » : seuls les champs différents (dénomination, adresse) ;
 *    le site internet, vide sur le poste, n'est pas demandé ;
 *  - on prend la dénomination importée, on garde l'adresse actuelle, puis « Confirmer l'import » ;
 *  - la fiche établissement montre la nouvelle dénomination, l'ancienne adresse et le site complété.
 *
 * Le mock navigateur ne déchiffre pas : le fichier .pcrexp est ici le JSON en clair
 * `{ "etablissements": [...] }` (voir lireFichierImportMock dans src/lib/__mocks__/dev-data.ts).
 */
import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import type { ElementHandle, Page } from 'puppeteer';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import {
  clickButton,
  fill,
  goto,
  openSession,
  waitForModalOpen,
  waitForText,
  type Session,
} from './helpers';

const DENOMINATION_IMPORTEE = 'Clinique Importée E2E';
const SIRET_POSTE = '12345678900015';
const ADRESSE_IMPORTEE = '1 avenue Importée E2E';
const SITE_IMPORTE = 'www.import-e2e.fr';

describe('Import — conflits avec l\'établissement existant (E2E)', { timeout: 180_000 }, () => {
  let s: Session;
  let page: Page;
  let dir: string;
  let fichier: string;

  beforeAll(async () => {
    dir = fs.mkdtempSync(path.join(os.tmpdir(), 'pcr-e2e-import-'));
    fichier = path.join(dir, 'sauvegarde.pcrexp');
    fs.writeFileSync(fichier, JSON.stringify({
      etablissements: [{
        id: 1,
        denomination: DENOMINATION_IMPORTEE,
        siret: SIRET_POSTE,
        adresse: ADRESSE_IMPORTEE,
        ville: 'Paris',
        site_internet: SITE_IMPORTE,
      }],
    }), 'utf-8');
    s = await openSession();
    page = s.page;
    await goto(page, '/');
    await waitForText(page, 'Échéances prioritaires');
  }, 90_000);

  afterAll(async () => {
    await s?.close();
    fs.rmSync(dir, { recursive: true, force: true });
  });

  it('liste les champs différents, applique les choix puis met à jour la fiche', async () => {
    await clickButton(page, 'Données', { exact: true });
    await clickButton(page, 'Importer (chiffré)');
    await waitForModalOpen(page);
    const input = (await page.$('#import-file')) as ElementHandle<HTMLInputElement>;
    await input.uploadFile(fichier);
    await fill(page, "Code d'export (16 caractères)", 'AB3KD7XQ2MPR9TW4');
    await clickButton(page, 'Importer', { exact: true });

    // Étape « Établissements » : aucun choix par défaut, rien n'est encore enregistré.
    await page.waitForSelector('[data-testid="import-rattachement"]');
    await waitForText(page, 'Même SIRET que');
    await page.focus('#rattachement-0-fusionner');
    await page.keyboard.press('Space');
    await clickButton(page, "Continuer l'import", { exact: true });

    await page.waitForSelector('[data-testid="import-conflits"]');
    const champs = await page.$$eval('[data-testid="import-conflits"] tr[data-champ]', rows =>
      rows.map(r => r.getAttribute('data-champ')));
    expect(champs).toEqual(['denomination', 'adresse']);

    await page.click('input[aria-label^="Dénomination : prendre la valeur importée"]');
    await clickButton(page, "Confirmer l'import", { exact: true });
    await waitForText(page, 'Import réussi');
    await waitForText(page, "2 champ(s) de l'établissement mis à jour");
    await clickButton(page, 'Fermer', { exact: true });

    await goto(page, '/etablissement');
    await waitForText(page, DENOMINATION_IMPORTEE);
    await waitForText(page, SITE_IMPORTE);
    const texte = await page.evaluate(() => document.body.innerText);
    expect(texte).not.toContain(ADRESSE_IMPORTEE);
  });
});
