/**
 * E2E : cycle complet du statut d'habilitation (badge d'en-tête de la fiche travailleur).
 *
 * Prérequis : `npm run dev` sur http://localhost:1420 — lancer avec `npm run test:e2e`.
 *
 *  1. Crée l'appareil « Scanographe E2E » et lui ajoute une compétence requise
 *  2. Crée le travailleur « E2ETEST Hab » → badge « Non renseigné »
 *  3. Assigne l'appareil, renseigne les 5 items (dates valides) → « Partielle »
 *     (dates OK mais compétence requise non validée)
 *  4. Valide la compétence → « À jour » (régression : vacuous truth)
 *  5. Invalide la compétence → « Partielle »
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

  it('crée « Scanographe E2E » et lui ajoute la première compétence requise', async () => {
    await goto(page, '/appareils');
    await clickButton(page, 'Ajouter un appareil');
    await waitForModalOpen(page);
    await fill(page, 'Désignation', 'Scanographe E2E');
    await pressEnterIn(page, 'Désignation');
    await waitForModalClosed(page);

    await clickRow(page, 'Scanographe E2E');
    await waitForText(page, 'Compétences requises');
    await clickButton(page, 'Mise sous tension');
    await waitForText(page, '1 sélectionnée');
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
      Array.from(document.querySelectorAll('button')).some(b => b.title === 'Retirer cet appareil'),
    );

    await renseignerItem(page, 'Dosimétrie passive', 'Date de réalisation', VALID_DATE);
    await renseignerItem(page, 'Dosimétrie opérationnelle', 'Date de réalisation', VALID_DATE);
    await renseignerItem(page, 'Formation RP travailleurs', 'Date de réalisation', VALID_DATE);
    await renseignerItem(page, 'Formation RP patients', 'Date de réalisation', VALID_DATE);
    await renseignerItem(page, 'Visite médicale', 'Date de visite', VALID_DATE);

    await waitForHeaderBadge(page, 'Partielle');
    expect(await headerBadge(page)).toBe('Partielle');
  });

  it('valide « Mise sous tension de l\'appareil » → « À jour »', async () => {
    await waitForText(page, 'Compétences par appareil');
    await clickButton(page, 'Mise sous tension');
    await waitForText(page, 'Valider la compétence');
    // Date de validation préremplie à aujourd'hui : Entrée valide.
    await pressEnterIn(page, 'Date de validation');
    await waitForModalClosed(page);

    await waitForHeaderBadge(page, 'À jour');
    expect(await headerBadge(page)).toBe('À jour');
  });

  it('invalide la compétence → « Partielle »', async () => {
    await clickButton(page, 'Mise sous tension');
    await waitForText(page, 'Modifier la validation');
    await clickButton(page, 'Invalider', { exact: true });
    await waitForModalClosed(page);

    await waitForHeaderBadge(page, 'Partielle');
    expect(await headerBadge(page)).toBe('Partielle');
  });
});
