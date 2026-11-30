/**
 * E2E : saisie des 5 items d'habilitation et cohérence des badges avec la date du jour.
 *
 *  - badges initiaux « Non renseigné » ;
 *  - date de réalisation future refusée ;
 *  - dates calculées relativement à aujourd'hui → En retard / À prévoir / À jour ;
 *  - visite médicale 15/01/2026 + 6 mois → « échéance le 15/07/2026 » ;
 *  - mode « Date de péremption directe » : péremption antérieure à la visite refusée ;
 *  - badge d'en-tête = pire statut des items.
 */
import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import type { ElementHandle, Page } from 'puppeteer';
import {
  addDaysIso,
  addMonthsIso,
  clickButton,
  clickRow,
  expectedStatus,
  waitForFieldValue,
  fill,
  goto,
  isoToFr,
  isoToKeys,
  openSession,
  pressEnterIn,
  pressEscape,
  todayIso,
  waitForFieldError,
  waitForHeaderBadge,
  waitForModalClosed,
  waitForModalOpen,
  waitForText,
  type Session,
  type Status,
} from './helpers';

const TODAY = todayIso();

// Renouvellements (src/lib/deadlines.ts) et délais d'alerte par défaut (mock : 1 mois, visite 3 mois).
const ITEMS = {
  passive: { title: 'Dosimétrie passive', months: 24, alert: 1, date: addMonthsIso(TODAY, -25) }, // échue il y a ~1 mois
  operationnelle: { title: 'Dosimétrie opérationnelle', months: 24, alert: 1, date: addDaysIso(addMonthsIso(TODAY, -24), 10) }, // échéance dans 10 j
  rpTravailleurs: { title: 'Formation RP travailleurs', months: 36, alert: 1, date: addMonthsIso(TODAY, -6) },
  rpPatients: { title: 'Formation RP patients', months: 84, alert: 1, date: addMonthsIso(TODAY, -12) },
} as const;

const VISITE_DATE = '2026-01-15';
const VISITE_DEADLINE = '2026-07-15';

interface ItemRow { title: string; sub: string; badge: string }

async function itemRows(page: Page): Promise<ItemRow[]> {
  return page.evaluate(() =>
    Array.from(document.querySelectorAll('[role="button"]'))
      .filter(r => r.querySelector('.font-medium'))
      .map(r => ({
        title: r.querySelector('.font-medium')?.textContent?.trim() ?? '',
        sub: (r.querySelector('.text-xs') as HTMLElement | null)?.innerText.replace(/\s+/g, ' ').trim() ?? '',
        badge: r.querySelector('span.rounded-full')?.textContent?.trim() ?? '',
      })),
  );
}

async function waitForItem(page: Page, title: string, pred: { badge?: string; subContains?: string }) {
  try {
    await page.waitForFunction(
      (t: string, b: string | null, sc: string | null) => {
        const row = Array.from(document.querySelectorAll('[role="button"]')).find(
          r => r.querySelector('.font-medium')?.textContent?.trim() === t,
        );
        if (!row) return false;
        const badge = row.querySelector('span.rounded-full')?.textContent?.trim();
        const sub = (row.querySelector('.text-xs') as HTMLElement | null)?.innerText.replace(/\s+/g, ' ') ?? '';
        return (b === null || badge === b) && (sc === null || sub.includes(sc));
      },
      {},
      title,
      pred.badge ?? null,
      pred.subContains ?? null,
    );
  } catch (e) {
    const row = (await itemRows(page)).find(r => r.title === title);
    throw new Error(`Item « ${title} » attendu ${JSON.stringify(pred)} — obtenu ${JSON.stringify(row)}`, { cause: e });
  }
}

async function openItem(page: Page, title: string) {
  await clickButton(page, title);
  await waitForModalOpen(page);
}

describe('Habilitation — items, échéances et badges (E2E)', { timeout: 180_000 }, () => {
  let s: Session;
  let page: Page;

  beforeAll(async () => {
    s = await openSession();
    page = s.page;
    // Travailleur de test
    await goto(page, '/travailleurs');
    await clickButton(page, 'Ajouter un travailleur');
    await waitForModalOpen(page);
    await fill(page, 'Nom', 'Martin');
    await fill(page, 'Prénom', 'Lucie');
    await pressEnterIn(page, 'Prénom');
    await waitForModalClosed(page);
    await clickRow(page, 'Martin');
    await waitForText(page, 'Lucie Martin');
    await clickButton(page, 'Habilitation', { exact: true });
    await waitForText(page, "Items d'habilitation");
  }, 90_000);

  afterAll(async () => {
    await s?.close();
  });

  it('affiche « Non renseigné » pour les 5 items et dans l\'en-tête', async () => {
    const rows = await itemRows(page);
    expect(rows.map(r => r.title)).toEqual([
      'Dosimétrie passive',
      'Dosimétrie opérationnelle',
      'Formation RP travailleurs',
      'Formation RP patients',
      'Visite médicale',
    ]);
    for (const r of rows) expect(r.badge, r.title).toBe('Non renseigné');
    await waitForHeaderBadge(page, 'Non renseigné');
  });

  it('refuse une date de réalisation dans le futur', async () => {
    await openItem(page, ITEMS.passive.title);
    await fill(page, 'Date de réalisation', isoToKeys(addDaysIso(TODAY, 1)));
    await pressEnterIn(page, 'Date de réalisation');
    await waitForFieldError(page, 'Date de réalisation', 'ne peut pas être dans le futur');
    await waitForText(page, 'Dosimétrie passive');
    // Échap ferme sans enregistrer.
    await pressEscape(page);
    await waitForModalClosed(page);
    await waitForItem(page, ITEMS.passive.title, { badge: 'Non renseigné' });
  });

  it('renseigne dosimétries et formations → badges cohérents avec la date du jour', async () => {
    for (const item of Object.values(ITEMS)) {
      await openItem(page, item.title);
      await fill(page, 'Date de réalisation', isoToKeys(item.date));
      const deadline = addMonthsIso(item.date, item.months);
      await waitForText(page, `Prochaine échéance : ${isoToFr(deadline)}`);
      await pressEnterIn(page, 'Date de réalisation');
      await waitForModalClosed(page);
      await waitForItem(page, item.title, {
        badge: expectedStatus(deadline, item.alert),
        subContains: `Réalisé le ${isoToFr(item.date)} · échéance le ${isoToFr(deadline)}`,
      });
    }
    // Sanity : la sélection de dates couvre bien les trois statuts datés.
    const badges = (await itemRows(page)).map(r => r.badge);
    expect(badges.slice(0, 4)).toEqual(['En retard', 'À prévoir', 'À jour', 'À jour']);
  });

  it('visite médicale 15/01/2026 + 6 mois → « échéance le 15/07/2026 »', async () => {
    await openItem(page, 'Visite médicale');
    await fill(page, 'Date de visite', isoToKeys(VISITE_DATE));
    await fill(page, 'Durée de validité (mois)', '6');
    await waitForText(page, `Péremption calculée : ${isoToFr(VISITE_DEADLINE)}`);
    await pressEnterIn(page, 'Durée de validité (mois)');
    await waitForModalClosed(page);

    const expected: Status = expectedStatus(VISITE_DEADLINE, 3);
    await waitForItem(page, 'Visite médicale', {
      badge: expected,
      subContains: `Réalisé le 15/01/2026 · échéance le 15/07/2026`,
    });
  });

  it('mode « date de péremption directe » : péremption antérieure à la visite refusée', async () => {
    await openItem(page, 'Visite médicale');
    // Le libellé englobe le bouton radio : clic sur le texte.
    const radio = await page.waitForFunction(() =>
      Array.from(document.querySelectorAll('label')).find(l => l.textContent?.includes('Date de péremption directe')) ?? null,
    );
    await (radio.asElement() as ElementHandle<Element>).click();
    await waitForText(page, 'Date de péremption');
    await waitForFieldValue(page, 'Date de visite', '15/01/2026');

    await fill(page, 'Date de péremption', '01012026');
    await pressEnterIn(page, 'Date de péremption');
    await waitForFieldError(page, 'Date de péremption', 'doit être postérieure à la date de visite (15/01/2026)');

    // Annulation : rien n'est enregistré.
    await pressEscape(page);
    await waitForModalClosed(page);
    await waitForItem(page, 'Visite médicale', { subContains: 'échéance le 15/07/2026' });
  });

  it('badge d\'en-tête = pire statut des items', async () => {
    const rows = await itemRows(page);
    const order: Status[] = ['En retard', 'À prévoir', 'À jour', 'Non renseigné'];
    const worst = order.find(st => rows.some(r => r.badge === st))!;
    await waitForHeaderBadge(page, worst);
    expect(worst).toBe('En retard');
  });
});
