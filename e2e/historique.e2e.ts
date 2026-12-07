/**
 * E2E : historique des contrôles (lot R, décisions du 07/12/2026).
 *
 *  1. Deux appareils ; VT internes et pannes sur plusieurs années (saisies depuis la fiche).
 *  2. Fiche : les cartes ne montrent que la dernière entrée et « Voir tout l'historique » ;
 *     l'onglet « Historique » (à droite de « Maintenances ») montre tout, lignes modifiables ;
 *     libellé « Date de la réparation ».
 *  3. Lien « Voir l'historique de tous les appareils » → page /historique, cet appareil ouvert.
 *  4. Page : lecture seule, sections repliées, filtre par type (appareil seul ouvert d'office),
 *     réinitialisation, export PDF ; un appareil supprimé disparaît de l'historique.
 */
import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import type { Page } from 'puppeteer';
import {
  addMonthsIso,
  clickButton,
  clickNav,
  clickRow,
  fill,
  fillDate,
  goto,
  isoToFr,
  openSession,
  pressEnterIn,
  pressEscape,
  selectOption,
  todayIso,
  waitForFieldValue,
  waitForModalClosed,
  waitForModalOpen,
  waitForNoText,
  waitForText,
  type Session,
} from './helpers';

const TODAY = todayIso();
const VT_ANCIENNE = addMonthsIso(TODAY, -25);
const VT_RECENTE = addMonthsIso(TODAY, -1);
const PANNE_ANCIENNE = addMonthsIso(TODAY, -30);
const PANNE_RECENTE = addMonthsIso(TODAY, -2);

async function ouvrirOnglet(page: Page, id: 'controles' | 'maintenances' | 'historique'): Promise<void> {
  await page.waitForSelector(`#onglet-${id}`);
  await page.click(`#onglet-${id}`);
  await page.waitForFunction((i: string) => document.getElementById(`onglet-${i}`)?.getAttribute('aria-selected') === 'true', {}, id);
}

async function creerAppareil(page: Page, designation: string): Promise<void> {
  await goto(page, '/appareils');
  await clickButton(page, 'Ajouter un appareil');
  await waitForModalOpen(page);
  await fill(page, 'Désignation', designation);
  await pressEnterIn(page, 'Désignation');
  await waitForModalClosed(page);
  await waitForText(page, designation);
}

async function vtSimple(page: Page, iso: string): Promise<void> {
  await clickButton(page, 'Saisie simple', { exact: true });
  await waitForText(page, 'saisie simple');
  await fillDate(page, 'Date de réalisation', iso);
  await pressEnterIn(page, 'Date de réalisation');
  await waitForModalClosed(page);
}

async function panne(page: Page, type: string, iso: string): Promise<void> {
  await clickButton(page, 'Déclarer une panne');
  await waitForText(page, 'Nouvelle panne');
  await fill(page, 'Type de panne', type);
  await fillDate(page, 'Date de la réparation', iso);
  await fill(page, 'Constat', 'Constat E2E');
  await pressEnterIn(page, 'Type de panne');
  await waitForModalClosed(page);
}

/** aria-expanded du bouton de la section d'un appareil sur la page /historique (null : absente). */
async function sectionOuverte(page: Page, designation: string): Promise<string | null> {
  return page.evaluate((d: string) => {
    const b = Array.from(document.querySelectorAll('section button[aria-expanded]')).find(x => x.textContent?.trim().startsWith(d));
    return b ? b.getAttribute('aria-expanded') : null;
  }, designation);
}

describe('Historique des contrôles (E2E)', { timeout: 180_000 }, () => {
  let s: Session;
  let page: Page;

  beforeAll(async () => {
    s = await openSession();
    page = s.page;
  }, 90_000);

  afterAll(async () => {
    await s?.close();
  });

  it('saisies sur plusieurs années : les cartes ne montrent que la dernière entrée', async () => {
    await creerAppareil(page, 'Mobile HIST B');
    await creerAppareil(page, 'Arceau HIST A');
    await clickRow(page, 'Arceau HIST A');
    await ouvrirOnglet(page, 'controles');
    await vtSimple(page, VT_ANCIENNE);
    await vtSimple(page, VT_RECENTE);
    await waitForText(page, "Voir tout l'historique (1 plus ancienne)");
    expect(await page.evaluate((d: string) => document.body.innerText.includes(d), isoToFr(VT_ANCIENNE))).toBe(false);

    await ouvrirOnglet(page, 'maintenances');
    await panne(page, 'Tube HIST', PANNE_ANCIENNE);
    await panne(page, 'Capteur HIST', PANNE_RECENTE);
    await waitForText(page, 'Capteur HIST');
    await waitForNoText(page, 'Tube HIST');
  });

  it('onglet « Historique » à droite de « Maintenances » : tout, du plus récent au plus ancien, lignes modifiables', async () => {
    const onglets = await page.evaluate(() => Array.from(document.querySelectorAll('[role="tab"]')).map(t => t.textContent?.trim()));
    expect(onglets).toEqual(['Informations', 'Contrôles', 'Maintenances', 'Historique']);
    await ouvrirOnglet(page, 'historique');
    await waitForText(page, 'Tube HIST');
    await waitForText(page, isoToFr(VT_ANCIENNE));
    const annees = await page.evaluate(() => Array.from(document.querySelectorAll('[role="tabpanel"] h3')).map(h => Number(h.textContent)));
    expect(annees.length).toBeGreaterThanOrEqual(2);
    expect([...annees].sort((a, b) => b - a)).toEqual(annees);

    // Ancienne panne corrigeable depuis l'historique, libellé « Date de la réparation ».
    await page.evaluate((label: string) => {
      (document.querySelector(`button[aria-label="${label}"]`) as HTMLButtonElement).click();
    }, `Modifier : panne « Tube HIST » réparée le ${isoToFr(PANNE_ANCIENNE)}`);
    await waitForModalOpen(page);
    await waitForFieldValue(page, 'Date de la réparation', isoToFr(PANNE_ANCIENNE));
    await pressEscape(page);
    await waitForModalClosed(page);
  });

  it("lien « Voir l'historique de tous les appareils » : page /historique, cet appareil ouvert", async () => {
    await page.evaluate(() => (document.querySelector('[data-testid="lien-historique-global"]') as HTMLAnchorElement).click());
    await page.waitForFunction(() => location.pathname === '/historique' && /ouvrir=\d+/.test(location.search));
    await waitForText(page, 'Mobile HIST B');
    await page.waitForFunction(() => document.querySelectorAll('section button[aria-expanded]').length === 2);
    expect(await sectionOuverte(page, 'Arceau HIST A')).toBe('true');
    expect(await sectionOuverte(page, 'Mobile HIST B')).toBe('false');
    // Lecture seule : aucun bouton de modification ou de suppression.
    const actions = await page.evaluate(() => Array.from(document.querySelectorAll('main button')).filter(b => /^(Modifier|Supprimer|Joindre)/.test(b.textContent?.trim() ?? '')).length);
    expect(actions).toBe(0);
  });

  it('barre latérale, filtre par type, réinitialisation, export PDF', async () => {
    await goto(page, '/');
    await clickNav(page, 'Historique');
    await page.waitForFunction(() => document.querySelectorAll('section button[aria-expanded]').length === 2);
    expect(await sectionOuverte(page, 'Arceau HIST A')).toBe('false');
    await waitForText(page, '2 VT · 2 maintenances');

    await selectOption(page, 'Type', 'panne');
    await page.waitForFunction(() => document.querySelectorAll('section button[aria-expanded]').length === 1);
    expect(await sectionOuverte(page, 'Arceau HIST A')).toBe('true');
    await waitForText(page, '(filtres appliqués)');

    await clickButton(page, 'Exporter en PDF');
    await waitForText(page, 'PDF enregistré');

    await selectOption(page, 'Type', 'preventive');
    await waitForText(page, 'Aucune entrée ne correspond aux filtres.');
    await clickButton(page, 'Réinitialiser les filtres');
    await page.waitForFunction(() => document.querySelectorAll('section button[aria-expanded]').length === 2);
  });

  it("un appareil supprimé disparaît de l'historique", async () => {
    await goto(page, '/appareils');
    await clickRow(page, 'Mobile HIST B');
    await waitForText(page, 'Mobile HIST B');
    await clickButton(page, 'Supprimer', { exact: true });
    await page.waitForSelector('[role="dialog"][aria-label="Supprimer l\'appareil"]');
    await page.waitForFunction(() => {
      const d = document.querySelector('[role="dialog"][aria-label="Supprimer l\'appareil"]');
      const b = Array.from(d?.querySelectorAll('button') ?? []).find(x => x.textContent?.trim() === 'Supprimer') as HTMLButtonElement | undefined;
      if (!b || b.disabled) return false;
      b.click();
      return true;
    });
    await page.waitForFunction(() => location.pathname === '/appareils');
    await goto(page, '/historique');
    await waitForText(page, 'Arceau HIST A');
    expect(await sectionOuverte(page, 'Mobile HIST B')).toBeNull();
  });
});
