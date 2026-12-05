/**
 * E2E : cycle complet du statut d'habilitation (badge d'en-tête de la fiche travailleur).
 *
 * Prérequis : `npm run dev` sur http://localhost:1420 — lancer avec `npm run test:e2e`.
 *
 *  1. Crée l'appareil « Scanographe E2E » (fiche : « Travailleurs affectés », plus de
 *     « Compétences requises »)
 *  2. Crée le travailleur « E2ETEST Hab » → badge « Non renseigné »
 *  3. Assigne l'appareil (« À former »), inscrit aux 2 dosimétries et renseigne les 3 autres
 *     items (dates valides) → « Partielle »
 *  4. Rédige l'évaluation des compétences (lot F : exigée dès qu'un appareil est assigné), tout
 *     « Acquis » → « Habilité au poste », toujours « Partielle » (appareil « À former »)
 *  5. Saisit la formation à l'appareil (lot G, date du jour par défaut) → « Formé le … », « À jour »
 *  6. Efface la date (confirmation sur place) → « À former », « Partielle »
 *  7. Saisie groupée depuis la fiche appareil → « Formé le … » ; la fiche travailleur repasse « À jour »
 *  8. Retire l'appareil puis le réassigne → la date de formation est retrouvée, « À jour »
 */
import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import type { ElementHandle, Page } from 'puppeteer';
import {
  addMonthsIso,
  clickButton,
  clickRow,
  fill,
  goto,
  headerBadge,
  isoToFr,
  isoToKeys,
  openSession,
  pressEnterIn,
  todayIso,
  waitForHeaderBadge,
  waitForModalClosed,
  waitForModalOpen,
  waitForText,
  type Session,
} from './helpers';

/** Rouvre l'onglet Habilitation de « E2ETEST Hab ». */
async function ouvrirHabilitation(page: Page) {
  await goto(page, '/travailleurs');
  await clickRow(page, 'E2ETEST');
  await waitForText(page, 'Hab E2ETEST');
  await clickButton(page, 'Habilitation', { exact: true });
  await waitForText(page, "Items d'habilitation");
}

// ~6 mois avant aujourd'hui : dans toutes les plages de validité, hors seuils d'alerte.
const VALID_DATE = addMonthsIso(todayIso(), -6);

/** Ouvre l'item d'habilitation `title`, saisit la date au clavier et enregistre (Entrée). */
async function renseignerItem(page: Page, title: string, dateLabel: string, iso: string) {
  await clickButton(page, title); // ligne role="button" : on passe par le texte
  await waitForModalOpen(page);
  await fill(page, dateLabel, isoToKeys(iso));
  await pressEnterIn(page, dateLabel);
  await waitForModalClosed(page);
}

/** Inscrit le travailleur à une dosimétrie (lot E : pas d'échéance, date d'inscription ; pas de choix inscrit / non inscrit). */
async function inscrireDosimetrie(page: Page, title: string, iso: string) {
  await clickButton(page, title);
  await waitForModalOpen(page);
  await fill(page, "Date d'inscription", isoToKeys(iso));
  await pressEnterIn(page, "Date d'inscription");
  await waitForModalClosed(page);
}

describe('Habilitation — cycle complet du badge (E2E)', { timeout: 180_000 }, () => {
  let s: Session;
  let page: Page;

  beforeAll(async () => {
    s = await openSession();
    page = s.page;
  }, 45_000);

  afterAll(async () => {
    await s?.close();
  });

  it('crée « Scanographe E2E » : fiche avec « Travailleurs affectés », sans compétences requises', async () => {
    await goto(page, '/appareils');
    await clickButton(page, 'Ajouter un appareil');
    await waitForModalOpen(page);
    await fill(page, 'Désignation', 'Scanographe E2E');
    await pressEnterIn(page, 'Désignation');
    await waitForModalClosed(page);

    await clickRow(page, 'Scanographe E2E');
    await waitForText(page, 'Informations générales');
    await waitForText(page, 'Travailleurs affectés');
    expect(await page.evaluate(() => document.body.innerText.includes('Compétences requises'))).toBe(false);
  });

  it('crée « E2ETEST Hab » → badge initial « Non renseigné »', async () => {
    await goto(page, '/travailleurs');
    await clickButton(page, 'Ajouter un travailleur');
    await waitForModalOpen(page);
    await fill(page, 'Nom', 'E2ETEST');
    await fill(page, 'Prénom', 'Hab');
    await pressEnterIn(page, 'Prénom');
    await waitForModalClosed(page);

    await clickRow(page, 'E2ETEST');
    await waitForText(page, 'Hab E2ETEST');
    await waitForHeaderBadge(page, 'Non renseigné');
  });

  it('assigne l\'appareil et renseigne les 5 items → « Partielle »', async () => {
    await clickButton(page, 'Habilitation', { exact: true });
    await waitForText(page, "Items d'habilitation");
    await waitForText(page, 'Ajouter des appareils');

    // Coche « Scanographe E2E » dans la liste des appareils disponibles.
    const checkbox = await page.waitForFunction(() =>
      Array.from(document.querySelectorAll('label'))
        .find(l => l.textContent?.includes('Scanographe E2E'))
        ?.querySelector('input[type="checkbox"]') ?? null,
    );
    await (checkbox.asElement() as ElementHandle<Element>).click();
    await clickButton(page, 'Ajouter (1 sélectionné');
    await page.waitForFunction(() =>
      Array.from(document.querySelectorAll('button')).some(b => b.getAttribute('aria-label')?.startsWith('Retirer ') === true),
    );

    await inscrireDosimetrie(page, 'Dosimétrie passive', VALID_DATE);
    await inscrireDosimetrie(page, 'Dosimétrie opérationnelle', VALID_DATE);
    await renseignerItem(page, 'Formation RP travailleurs', 'Date de réalisation', VALID_DATE);
    await renseignerItem(page, 'Formation RP patients', 'Date de réalisation', VALID_DATE);
    await renseignerItem(page, 'Visite médicale', 'Date de visite', VALID_DATE);

    await waitForHeaderBadge(page, 'Partielle');
    expect(await headerBadge(page)).toBe('Partielle');
  });

  it("rédige l'évaluation des compétences (tout « Acquis ») depuis l'onglet → « Habilité au poste », encore « Partielle »", async () => {
    await clickButton(page, 'Rédiger une évaluation');
    await waitForText(page, "Enregistrer l'évaluation");
    // Travailleur présélectionné, date du jour par défaut : on cote les 14 items « A ».
    const acquis = await page.$$('input[type="radio"][value="A"]');
    expect(acquis).toHaveLength(14);
    // Clic dans le DOM : une notification (toast) peut recouvrir les derniers boutons radio,
    // un clic à la souris tomberait alors sur elle et laisserait un item non coté.
    for (const radio of acquis) await radio.evaluate(r => (r as HTMLInputElement).click());
    await clickButton(page, "Enregistrer l'évaluation", { exact: true });

    await waitForText(page, "Items d'habilitation");
    await waitForText(page, 'Habilité au poste');
    // L'appareil assigné n'a pas encore de date de formation.
    await waitForText(page, 'À former');
    await waitForHeaderBadge(page, 'Partielle');
  });

  it("saisit la formation à l'appareil (date du jour par défaut) → « Formé le … », « À jour »", async () => {
    await clickButton(page, 'Saisir la formation', { exact: true });
    await waitForText(page, 'Date de formation');
    await clickButton(page, 'Enregistrer', { exact: true });

    await waitForText(page, `Formé le ${isoToFr(todayIso())}`);
    await waitForHeaderBadge(page, 'À jour');
    expect(await headerBadge(page)).toBe('À jour');
  });

  it('efface la date après confirmation → « À former », « Partielle »', async () => {
    await clickButton(page, 'Effacer', { exact: true });
    await waitForText(page, "L'appareil repassera « À former »");
    await clickButton(page, 'Effacer la date', { exact: true });

    await waitForText(page, 'Saisir la formation');
    await waitForHeaderBadge(page, 'Partielle');
    expect(await headerBadge(page)).toBe('Partielle');
  });

  it('saisie groupée depuis la fiche appareil → « Formé le … », le travailleur repasse « À jour »', async () => {
    await goto(page, '/appareils');
    await clickRow(page, 'Scanographe E2E');
    await waitForText(page, 'Travailleurs affectés');
    await waitForText(page, 'À former');
    await clickButton(page, 'Saisir une formation', { exact: true });
    await clickButton(page, 'Cocher les travailleurs à former (1)', { exact: true });
    await clickButton(page, 'Enregistrer', { exact: true });
    await waitForText(page, `Formé le ${isoToFr(todayIso())}`);

    await ouvrirHabilitation(page);
    await waitForText(page, 'Appareils et formation');
    await waitForHeaderBadge(page, 'À jour');
    expect(await headerBadge(page)).toBe('À jour');
  });

  it("retire l'appareil puis le réassigne → date de formation retrouvée, « À jour »", async () => {
    const retirer = await page.waitForSelector('button[aria-label^="Retirer "]');
    await retirer!.evaluate(b => (b as HTMLButtonElement).click());
    await page.waitForFunction(() =>
      !Array.from(document.querySelectorAll('button')).some(b => b.getAttribute('aria-label')?.startsWith('Retirer ') === true),
    );
    await waitForText(page, 'Ajouter des appareils');

    const checkbox = await page.waitForFunction(() =>
      Array.from(document.querySelectorAll('label'))
        .find(l => l.textContent?.includes('Scanographe E2E'))
        ?.querySelector('input[type="checkbox"]') ?? null,
    );
    await (checkbox.asElement() as ElementHandle<Element>).click();
    await clickButton(page, 'Ajouter (1 sélectionné');

    await waitForText(page, `Formé le ${isoToFr(todayIso())}`);
    await waitForHeaderBadge(page, 'À jour');
    expect(await headerBadge(page)).toBe('À jour');
  });
});
