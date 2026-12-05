/**
 * E2E : bibliothèque de compétences.
 *
 *  - fil d'Ariane « Évaluations » (page des évaluations, compétences des appareils dessous) ;
 *  - doublon de libellé refusé (casse / espaces ignorés) ;
 *  - délai d'alerte > durée de validité refusé ;
 *  - création (toujours propre à l'appareil, lot F) → validité / alerte affichées ;
 *  - Échap ferme la modale.
 */
import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import type { ElementHandle, Page } from 'puppeteer';
import {
  breadcrumbCurrent,
  clickButton,
  clickNav,
  fill,
  goto,
  openSession,
  pressEnterIn,
  pressEscape,
  waitForFieldError,
  waitForModalClosed,
  waitForModalOpen,
  waitForNoFieldError,
  waitForText,
  type Session,
} from './helpers';

const LIBELLE = 'Contrôle du tablier plombé E2E';

describe('Compétences — bibliothèque (E2E)', { timeout: 180_000 }, () => {
  let s: Session;
  let page: Page;

  beforeAll(async () => {
    s = await openSession();
    page = s.page;
  }, 90_000);

  afterAll(async () => {
    await s?.close();
  });

  it("affiche le fil d'Ariane « Évaluations » (navigation par la barre latérale)", async () => {
    await goto(page, '/');
    await clickNav(page, 'Évaluations');
    await waitForText(page, 'Compétences des appareils');
    await page.waitForFunction(() => location.pathname === '/competences');
    expect(await breadcrumbCurrent(page)).toBe('Évaluations');
  });

  it('Échap ferme la modale d\'ajout', async () => {
    await clickButton(page, 'Ajouter une compétence');
    await waitForModalOpen(page);
    await pressEscape(page);
    await waitForModalClosed(page);
  });

  it('refuse un libellé déjà utilisé et une alerte supérieure à la durée', async () => {
    await clickButton(page, 'Ajouter une compétence');
    await waitForModalOpen(page);

    await fill(page, 'Libellé', "  mise sous tension de l'appareil ");
    await fill(page, 'Durée de validité (mois)', '12');
    await fill(page, 'Alerte avant péremption (mois)', '24');
    await pressEnterIn(page, 'Libellé');
    await waitForFieldError(page, 'Libellé', 'Une compétence porte déjà ce libellé');
    await waitForFieldError(page, 'Alerte avant péremption (mois)', "L'alerte (24 mois) ne peut pas dépasser la durée de validité (12 mois)");
    await waitForText(page, 'Ajouter une compétence');
  });

  it("crée la compétence corrigée → propre à l'appareil, sans appareil lié pour l'instant", async () => {
    await fill(page, 'Libellé', LIBELLE);
    await waitForNoFieldError(page, 'Libellé');
    await fill(page, 'Alerte avant péremption (mois)', '3');
    await waitForNoFieldError(page, 'Alerte avant péremption (mois)');
    await pressEnterIn(page, 'Alerte avant péremption (mois)');
    await waitForModalClosed(page);
    await waitForText(page, LIBELLE);

    const row = await page.evaluate((lib: string) => {
      const tr = Array.from(document.querySelectorAll('tbody tr')).find(r => r.textContent?.includes(lib));
      return tr ? Array.from(tr.querySelectorAll('td')).map(td => (td as HTMLElement).innerText.replace(/\s+/g, ' ').trim()) : null;
    }, LIBELLE);
    expect(row).not.toBeNull();
    expect(row![0]).toContain('Aucun appareil');
    expect(row![1]).toBe('12 mois');
    expect(row![2]).toBe('3 mois');
  });

  it('refuse aussi le doublon en modification d\'une autre compétence', async () => {
    const editBtn = await page.waitForFunction(() => {
      const tr = Array.from(document.querySelectorAll('tbody tr')).find(r => r.textContent?.includes('Compétence 5'));
      return Array.from(tr?.querySelectorAll('button') ?? []).find(b => b.textContent?.includes('Éditer')) ?? null;
    });
    await (editBtn.asElement() as ElementHandle<Element>).click();
    await waitForText(page, 'Modifier la compétence');
    await fill(page, 'Libellé', LIBELLE.toUpperCase());
    await pressEnterIn(page, 'Libellé');
    await waitForFieldError(page, 'Libellé', 'Une compétence porte déjà ce libellé');
    await pressEscape(page);
    await waitForModalClosed(page);
    await waitForText(page, 'Compétence 5');
  });
});
