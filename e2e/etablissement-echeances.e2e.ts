/**
 * E2E : fiche établissement — numéro d'enregistrement et inventaire IRSN.
 *
 *  - échéance d'enregistrement dans 5 mois (rappel 6 mois) → « À prévoir » ;
 *  - inventaire IRSN envoyé il y a un an moins 10 jours → échéance pré-remplie à envoi + 1 an
 *    (dans 10 jours, rappel 1 mois) → « À prévoir » ;
 *  - mêmes items sur la page Actions (catégorie « Établissement ») et le tableau de bord.
 */
import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import type { Page } from 'puppeteer';
import {
  addDaysIso,
  addMonthsIso,
  clickButton,
  clickNav,
  goto,
  isoToFr,
  isoToKeys,
  openSession,
  settle,
  todayIso,
  waitForText,
  type Session,
} from './helpers';

const TODAY = todayIso();
const NUMERO = 'CODEP-LYO-2024-012345';
const ENREGISTREMENT_ECHEANCE = addMonthsIso(TODAY, 5);
const IRSN_ENVOI = addDaysIso(addMonthsIso(TODAY, -12), 10);
const IRSN_ECHEANCE = addMonthsIso(IRSN_ENVOI, 12);

const valueOf = (page: Page, id: string) =>
  page.$eval(`#${id}`, el => (el as HTMLInputElement).value);

/** Vide le champ `#id` puis tape `text` (réessaie : le DateInput reformate pendant la saisie). */
async function typeInto(page: Page, id: string, text: string, expected = text): Promise<void> {
  for (let attempt = 0; attempt < 5; attempt++) {
    await page.focus(`#${id}`);
    await page.keyboard.down('Control');
    await page.keyboard.press('KeyA');
    await page.keyboard.up('Control');
    await page.keyboard.press('Backspace');
    await page.keyboard.type(text);
    await settle(page, 150);
    if ((await valueOf(page, id)) === expected) return;
  }
  expect(await valueOf(page, id)).toBe(expected);
}

async function rowsContaining(page: Page, text: string): Promise<string[]> {
  return page.evaluate((t: string) =>
    Array.from(document.querySelectorAll('tbody tr'))
      .map(tr => (tr as HTMLElement).innerText.replace(/\s+/g, ' ').trim())
      .filter(s => s.includes(t)), text);
}

describe('Établissement — numéro d\'enregistrement et inventaire IRSN (E2E)', { timeout: 180_000 }, () => {
  let s: Session;
  let page: Page;

  beforeAll(async () => {
    s = await openSession();
    page = s.page;
    await goto(page, '/etablissement');
    await waitForText(page, 'Inventaire IRSN');
  }, 90_000);

  afterAll(async () => {
    await s?.close();
  });

  it('pré-remplit l\'échéance IRSN à date d\'envoi + 1 an et enregistre', async () => {
    // Lot O : une section à la fois, chacune avec son « Modifier » / « Enregistrer ».
    await (await page.waitForSelector('#modifier-enregistrement:not([disabled])'))!.click();
    await typeInto(page, 'etab-numero_enregistrement', NUMERO);
    await typeInto(page, 'etab-enregistrement_date_echeance', isoToKeys(ENREGISTREMENT_ECHEANCE), isoToFr(ENREGISTREMENT_ECHEANCE));
    await clickButton(page, 'Enregistrer', { exact: true });
    await waitForText(page, NUMERO);
    await page.waitForFunction(() => document.activeElement?.id === 'modifier-enregistrement');

    await (await page.waitForSelector('#modifier-irsn:not([disabled])'))!.click();
    await typeInto(page, 'etab-irsn_date_envoi', isoToKeys(IRSN_ENVOI), isoToFr(IRSN_ENVOI));
    expect(await valueOf(page, 'etab-irsn_date_echeance')).toBe(isoToFr(IRSN_ECHEANCE));
    await clickButton(page, 'Enregistrer', { exact: true });
    await waitForText(page, 'Établissement mis à jour avec succès');
    await page.waitForFunction(() => document.activeElement?.id === 'modifier-irsn');
    const statuts = await page.evaluate(() =>
      ['enregistrement', 'inventaire_irsn'].map(t => document.querySelector(`[data-testid="statut-${t}"]`)?.textContent ?? ''));
    expect(statuts[0]).toContain('À prévoir');
    expect(statuts[0]).toContain(isoToFr(ENREGISTREMENT_ECHEANCE));
    expect(statuts[1]).toContain('À prévoir');
    expect(statuts[1]).toContain(isoToFr(IRSN_ECHEANCE));
  });

  it('page Actions : deux items « Établissement » à prévoir', async () => {
    await clickNav(page, 'Actions');
    await waitForText(page, 'Inventaire IRSN');
    const enregistrement = await rowsContaining(page, "Numéro d'enregistrement");
    const irsn = await rowsContaining(page, 'Inventaire IRSN');
    expect(enregistrement).toHaveLength(1);
    expect(enregistrement[0]).toContain(isoToFr(ENREGISTREMENT_ECHEANCE));
    expect(enregistrement[0]).toContain('À prévoir');
    expect(irsn).toHaveLength(1);
    expect(irsn[0]).toContain(isoToFr(IRSN_ECHEANCE));
    expect(irsn[0]).toContain('À prévoir');
  });

  it('tableau de bord : échéances prioritaires de l\'établissement', async () => {
    await clickNav(page, 'Dashboard');
    await waitForText(page, 'Échéances prioritaires');
    await waitForText(page, isoToFr(IRSN_ECHEANCE));
    const irsn = await rowsContaining(page, isoToFr(IRSN_ECHEANCE));
    expect(irsn[0]).toContain('Inventaire IRSN');
    expect(irsn[0]).toContain('À prévoir');
  });
});
