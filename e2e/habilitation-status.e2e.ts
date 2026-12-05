/**
 * E2E : cycle complet du statut d'habilitation (badge d'en-tête de la fiche travailleur).
 *
 * Prérequis : `npm run dev` sur http://localhost:1420 — lancer avec `npm run test:e2e`.
 *
 *  1. Crée l'appareil « Scanographe E2E » puis, depuis la page Compétences, le coche dans les
 *     « Appareils concernés » de « Mise sous tension de l'appareil »
 *  2. Crée le travailleur « E2ETEST Hab » → badge « Non renseigné »
 *  3. Assigne l'appareil, inscrit aux 2 dosimétries et renseigne les 3 autres items (dates valides) → « Partielle »
 *     (dates OK mais compétence requise non validée)
 *  4. Rédige l'évaluation des compétences (lot F : exigée dès qu'un appareil est assigné), tout
 *     « Acquis » → « Habilité au poste », toujours « Partielle » (compétence non validée)
 *  5. Valide la compétence → « À jour » (régression : vacuous truth)
 *  6. Invalide la compétence → « Partielle »
 *  7. Revalide, décoche l'appareil dans la page Compétences (un seul clic, validations
 *     conservées : décision C4), le recoche → la validation est retrouvée, « À jour »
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

/** Page Compétences : coche ou décoche « Scanographe E2E » pour « Mise sous tension » et enregistre. */
async function basculerAppareilConcerne(page: Page, verifierInfo: boolean) {
  await goto(page, '/competences');
  const editBtn = await page.waitForFunction(() => {
    const tr = Array.from(document.querySelectorAll('tbody tr')).find(r => r.textContent?.includes('Mise sous tension'));
    return Array.from(tr?.querySelectorAll('button') ?? []).find(b => b.textContent?.includes('Éditer')) ?? null;
  });
  await (editBtn.asElement() as ElementHandle<Element>).click();
  await waitForText(page, 'Appareils concernés');
  const appareilBox = await page.waitForFunction(() =>
    Array.from(document.querySelectorAll('[role="group"][aria-label="Appareils concernés"] label'))
      .find(l => l.textContent?.includes('Scanographe E2E'))
      ?.querySelector('input[type="checkbox"]:not(:disabled)') ?? null,
  );
  await (appareilBox.asElement() as ElementHandle<Element>).click();
  if (verifierInfo) await waitForText(page, 'validations déjà saisies pour Scanographe E2E sont conservées');
  await clickButton(page, 'Enregistrer', { exact: true });
  await waitForModalClosed(page);
}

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

  it('crée « Scanographe E2E » et le rend requis pour la première compétence (page Compétences)', async () => {
    await goto(page, '/appareils');
    await clickButton(page, 'Ajouter un appareil');
    await waitForModalOpen(page);
    await fill(page, 'Désignation', 'Scanographe E2E');
    await pressEnterIn(page, 'Désignation');
    await waitForModalClosed(page);

    // La fiche appareil ne gère plus les compétences requises.
    await clickRow(page, 'Scanographe E2E');
    await waitForText(page, 'Informations générales');
    expect(await page.evaluate(() => document.body.innerText.includes('Compétences requises'))).toBe(false);

    await goto(page, '/competences');
    const editBtn = await page.waitForFunction(() => {
      const tr = Array.from(document.querySelectorAll('tbody tr')).find(r => r.textContent?.includes('Mise sous tension'));
      return Array.from(tr?.querySelectorAll('button') ?? []).find(b => b.textContent?.includes('Éditer')) ?? null;
    });
    await (editBtn.asElement() as ElementHandle<Element>).click();
    await waitForText(page, 'Appareils concernés');
    const appareilBox = await page.waitForFunction(() =>
      Array.from(document.querySelectorAll('[role="group"][aria-label="Appareils concernés"] label'))
        .find(l => l.textContent?.includes('Scanographe E2E'))
        ?.querySelector('input[type="checkbox"]:not(:disabled)') ?? null,
    );
    await (appareilBox.asElement() as ElementHandle<Element>).click();
    await clickButton(page, 'Enregistrer', { exact: true });
    await waitForModalClosed(page);
    await waitForText(page, 'Appareils : Scanographe E2E');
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
    // La compétence de l'appareil n'est pas encore validée.
    await waitForHeaderBadge(page, 'Partielle');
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

  it("revalide, décoche puis recoche l'appareil concerné → validation conservée, « À jour »", async () => {
    await clickButton(page, 'Mise sous tension');
    await waitForText(page, 'Date de validation');
    await pressEnterIn(page, 'Date de validation');
    await waitForModalClosed(page);
    await waitForHeaderBadge(page, 'À jour');

    await basculerAppareilConcerne(page, true);
    await waitForText(page, 'Aucun appareil');
    await basculerAppareilConcerne(page, false);
    await waitForText(page, 'Appareils : Scanographe E2E');

    await ouvrirHabilitation(page);
    await waitForText(page, 'Compétences par appareil');
    await waitForHeaderBadge(page, 'À jour');
    expect(await headerBadge(page)).toBe('À jour');
  });
});
