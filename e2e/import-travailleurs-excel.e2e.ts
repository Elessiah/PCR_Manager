/**
 * E2E (lot V) : import de travailleurs depuis Excel, en mode mock (classeur fictif).
 *
 *  1. « Importer depuis Excel » → aperçu : compteurs, lignes avec statut, erreurs avec colonne
 *  2. « Importer 2 travailleurs » → rapport, les travailleurs apparaissent dans la liste
 *  3. Nouvel import du même fichier : les lignes sont « Déjà présent », rien à importer
 */
import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import type { Page } from 'puppeteer';
import {
  clickButton,
  goto,
  openSession,
  waitForModalClosed,
  waitForModalOpen,
  waitForText,
  type Session,
} from './helpers';

/** Cellules des lignes du tableau de l'aperçu (la liste des travailleurs reste derrière la fenêtre). */
async function lignesApercu(page: Page): Promise<string[][]> {
  return page.$$eval('[data-testid="import-excel-modal"] tbody tr', trs =>
    trs.map(tr => Array.from(tr.querySelectorAll('td')).map(td => (td as HTMLElement).innerText.trim())),
  );
}

async function compteur(page: Page, testId: string): Promise<string> {
  return page.$eval(`[data-testid="${testId}"] .font-mono`, el => (el as HTMLElement).innerText.trim());
}

describe('Import de travailleurs depuis Excel (E2E)', { timeout: 120_000 }, () => {
  let s: Session;
  let page: Page;

  beforeAll(async () => {
    s = await openSession();
    page = s.page;
  }, 90_000);

  afterAll(async () => {
    await s?.close();
  });

  it('affiche l\'aperçu puis importe les lignes valides', async () => {
    await goto(page, '/travailleurs');
    await clickButton(page, 'Importer depuis Excel');
    await waitForModalOpen(page);
    await waitForText(page, 'Importer depuis Excel : aperçu');

    expect(await compteur(page, 'import-excel-compte-a-importer')).toBe('3');
    expect(await compteur(page, 'import-excel-compte-deja-presents')).toBe('1');
    expect(await compteur(page, 'import-excel-compte-erreurs')).toBe('1');
    const lignes = await lignesApercu(page);
    expect(lignes.map(l => l[3])).toEqual(['À importer', 'À importer', 'À importer', 'Déjà présent', 'Erreur']);
    expect(lignes[4][4]).toContain('PRENOM');

    await clickButton(page, 'Importer 3 travailleurs');
    await waitForText(page, '3 travailleurs ajoutés');
    await clickButton(page, 'Fermer', { exact: true });
    await waitForModalClosed(page);
    await waitForText(page, 'Camille');
    await waitForText(page, 'Lucas');
  });

  it('un second import du même fichier ne recrée aucun travailleur', async () => {
    await clickButton(page, 'Importer depuis Excel');
    await waitForModalOpen(page);
    await waitForText(page, 'Importer depuis Excel : aperçu');
    expect(await compteur(page, 'import-excel-compte-a-importer')).toBe('0');
    expect(await compteur(page, 'import-excel-compte-deja-presents')).toBe('4');
    const disabled = await page.$eval('[data-testid="import-excel-confirmer"]', b => (b as HTMLButtonElement).disabled);
    expect(disabled).toBe(true);
    await clickButton(page, 'Annuler', { exact: true });
    await waitForModalClosed(page);
  });
});
