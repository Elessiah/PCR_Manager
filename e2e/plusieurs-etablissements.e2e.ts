/**
 * E2E (lot T) : plusieurs établissements sur un même poste.
 *
 *  1. Création d'un deuxième établissement depuis le sélecteur de la barre latérale
 *  2. Chaque établissement ne montre que ses travailleurs ; le changement est retenu au rechargement
 *  3. Suppression du deuxième établissement (dénomination tapée) : le premier reste intact
 */
import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import type { Page } from 'puppeteer';
import {
  clickButton,
  clickNav,
  fill,
  goto,
  openSession,
  pressEnterIn,
  waitForModalClosed,
  waitForModalOpen,
  waitForNoText,
  waitForText,
  type Session,
} from './helpers';

const SECOND = 'Clinique Seconde E2E';

async function ajouterTravailleur(page: Page, nom: string): Promise<void> {
  await clickButton(page, 'Ajouter un travailleur');
  await waitForModalOpen(page);
  await fill(page, 'Nom', nom);
  await fill(page, 'Prénom', 'Test');
  await pressEnterIn(page, 'Prénom');
  await waitForModalClosed(page);
  await waitForText(page, nom);
}

const valeurSelecteur = (page: Page) =>
  page.$eval('#etablissement-actif', e => (e as HTMLSelectElement).selectedOptions[0]?.textContent ?? '');

describe('Plusieurs établissements (E2E)', { timeout: 180_000 }, () => {
  let s: Session;
  let page: Page;

  beforeAll(async () => {
    s = await openSession();
    page = s.page;
  }, 90_000);

  afterAll(async () => {
    await s?.close();
  });

  it('crée un deuxième établissement et passe dessus', async () => {
    await goto(page, '/travailleurs');
    await ajouterTravailleur(page, 'PREMIERETAB');

    await clickButton(page, 'Nouvel établissement');
    await waitForModalOpen(page);
    await fill(page, 'Dénomination', SECOND);
    await clickButton(page, "Créer l'établissement");
    await waitForModalClosed(page);
    await page.waitForSelector('#etablissement-actif');
    expect(await valeurSelecteur(page)).toBe(SECOND);
    expect(new URL(page.url()).pathname).toBe('/etablissement');
  });

  it("chaque établissement ne montre que ses travailleurs, et l'établissement actif est retenu", async () => {
    await clickNav(page, 'Travailleurs');
    await waitForText(page, 'Ajouter un travailleur');
    await waitForNoText(page, 'PREMIERETAB');
    await ajouterTravailleur(page, 'SECONDETAB');

    // Retour sur le premier : seul son travailleur est affiché.
    const premier = await page.$eval('#etablissement-actif', e =>
      Array.from((e as HTMLSelectElement).options).find(o => !o.selected)?.value ?? '');
    await page.select('#etablissement-actif', premier);
    await waitForText(page, 'PREMIERETAB');
    await waitForNoText(page, 'SECONDETAB');

    // Rechargement : l'établissement choisi reste actif.
    await goto(page, '/travailleurs');
    await waitForText(page, 'PREMIERETAB');
    expect(await valeurSelecteur(page)).not.toBe(SECOND);
  });

  it('supprime le deuxième établissement après confirmation, sans toucher au premier', async () => {
    const second = await page.$eval('#etablissement-actif', (e, nom) =>
      Array.from((e as HTMLSelectElement).options).find(o => o.textContent === nom)?.value ?? '', SECOND);
    await page.select('#etablissement-actif', second);
    await waitForText(page, 'SECONDETAB');

    await clickNav(page, 'Établissement');
    await clickButton(page, 'Supprimer cet établissement');
    await fill(page, 'Pour confirmer', SECOND.slice(0, -1));
    expect(await page.$eval('button[type="submit"][disabled]', b => b.textContent)).toContain('Supprimer définitivement');
    await fill(page, 'Pour confirmer', SECOND);
    await clickButton(page, 'Supprimer définitivement');
    await waitForText(page, 'supprimé, avec toutes ses données');

    // Un seul établissement : plus de liste, son nom seulement.
    await page.waitForSelector('[data-testid="etablissement-actif-nom"]');
    await clickNav(page, 'Travailleurs');
    await waitForText(page, 'PREMIERETAB');
    await waitForNoText(page, 'SECONDETAB');
  });
});
