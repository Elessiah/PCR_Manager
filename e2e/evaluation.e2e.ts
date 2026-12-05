/**
 * E2E : évaluation des compétences par grille (lot F).
 *
 *  1. Crée « E2EEVAL Lea » puis, depuis la page Évaluations, rédige un brouillon (1 item coté) :
 *     « Brouillon » dans l'historique, sans export PDF, le travailleur reste « Non évalué ».
 *  2. Termine le brouillon (Modifier, tout « Acquis ») → « Habilité au poste ».
 *  3. Exporte le PDF → « PDF enregistré », fichier « Evaluation_E2EEVAL_Lea_<date>.pdf ».
 *  4. Supprime l'évaluation (confirmation dans la ligne) → « Non évalué ».
 *  5. Barre latérale « Évaluations » → page /evaluations, fil d'Ariane « Évaluations » ;
 *     l'ancienne adresse /competences y renvoie (lot G).
 */
import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import type { Page } from 'puppeteer';
import {
  breadcrumbCurrent,
  clickButton,
  clickNav,
  fill,
  goto,
  openSession,
  pressEnterIn,
  todayIso,
  waitForModalClosed,
  waitForModalOpen,
  waitForNoText,
  waitForNoToast,
  waitForText,
  type Session,
} from './helpers';

/** Clique le bouton dont le nom accessible (aria-label) est `nom`, centré à l'écran : en bas de
 *  page, la notification (toast) de l'enregistrement précédent le recouvrirait. */
async function clickAria(page: Page, nom: string) {
  const bouton = await page.waitForSelector(`button[aria-label="${nom}"]`);
  await bouton!.evaluate(b => b.scrollIntoView({ block: 'center' }));
  await bouton!.click();
}

describe('Évaluation des compétences (E2E)', { timeout: 180_000 }, () => {
  let s: Session;
  let page: Page;
  const dateFr = todayIso().split('-').reverse().join('/');

  beforeAll(async () => {
    s = await openSession();
    page = s.page;
  }, 45_000);

  afterAll(async () => {
    await s?.close();
  });

  it('rédige un brouillon depuis la page Évaluations → « Brouillon », sans PDF', async () => {
    await goto(page, '/travailleurs');
    await clickButton(page, 'Ajouter un travailleur');
    await waitForModalOpen(page);
    await fill(page, 'Nom', 'E2EEVAL');
    await fill(page, 'Prénom', 'Lea');
    await pressEnterIn(page, 'Prénom');
    await waitForModalClosed(page);

    await clickNav(page, 'Évaluations');
    await waitForText(page, 'E2EEVAL');
    await clickButton(page, 'Rédiger une évaluation');
    await waitForText(page, "Enregistrer l'évaluation");
    await page.waitForFunction(() => {
      const select = document.getElementById('evaluation-travailleur') as HTMLSelectElement | null;
      return !!select && Array.from(select.options).some(o => o.text.includes('E2EEVAL'));
    });
    const valeur = await page.evaluate(() => {
      const select = document.getElementById('evaluation-travailleur') as HTMLSelectElement;
      return Array.from(select.options).find(o => o.text.includes('E2EEVAL'))!.value;
    });
    await page.select('#evaluation-travailleur', valeur);
    const premier = await page.waitForSelector('input[type="radio"][value="E"]');
    await premier!.click();
    await clickButton(page, 'Enregistrer en brouillon', { exact: true });

    await waitForText(page, "Items d'habilitation");
    await waitForText(page, '1 item coté sur 14');
    expect(await page.$(`button[aria-label="Exporter en PDF l'évaluation du ${dateFr}"]`)).toBeNull();
    await waitForText(page, 'Non évalué');
  });

  it('termine le brouillon (tout « Acquis ») → « Habilité au poste »', async () => {
    await clickAria(page, `Modifier l'évaluation du ${dateFr}`);
    await waitForText(page, "Modifier l'évaluation");
    const acquis = await page.$$('input[type="radio"][value="A"]');
    expect(acquis).toHaveLength(14);
    // Clic dans le DOM : une notification (toast) peut recouvrir les derniers boutons radio,
    // un clic à la souris tomberait alors sur elle et laisserait un item non coté.
    for (const radio of acquis) await radio.evaluate(r => (r as HTMLInputElement).click());
    // Entrée dans le champ date (envoi du formulaire) : la notification « Brouillon enregistré »
    // peut encore recouvrir les boutons en bas de page.
    await pressEnterIn(page, "Date de l'évaluation");

    await waitForText(page, "Items d'habilitation");
    await waitForText(page, 'Habilité au poste');
    await waitForNoText(page, 'item coté sur 14');
  });

  it('exporte le PDF → « PDF enregistré », nommé NOM_Prenom_date', async () => {
    await clickAria(page, `Exporter en PDF l'évaluation du ${dateFr}`);
    await waitForText(page, 'PDF enregistré');

    const pdf = await page.evaluate(() => {
      const d = (globalThis as { __dernierPdfMock?: { nomFichier: string; fileB64: string } }).__dernierPdfMock;
      return d ? { nom: d.nomFichier, debut: atob(d.fileB64).slice(0, 5) } : null;
    });
    expect(pdf).toEqual({ nom: `Evaluation_E2EEVAL_Lea_${todayIso()}.pdf`, debut: '%PDF-' });
  });

  it("supprime l'évaluation après confirmation dans la ligne → « Non évalué »", async () => {
    // Notification « PDF enregistré » du test précédent : on attend qu'elle ait disparu (pointeur
    // écarté, sinon elle reste affichée) avant tout clic, au lieu d'esquiver son recouvrement.
    await waitForNoToast(page);
    await clickAria(page, `Supprimer l'évaluation du ${dateFr}`);
    await waitForText(page, `Supprimer l'évaluation du ${dateFr} ?`);
    // Bouton de la confirmation dans la ligne (pas « Supprimer » le travailleur de l'en-tête).
    const confirmer = await page.waitForSelector('[role="group"][aria-label="Confirmer la suppression"] button');
    await confirmer!.evaluate(b => (b as HTMLButtonElement).click());

    // Signal intermédiaire (la suppression a abouti), puis la liste vide : délais doublés, la
    // suppression recharge l'historique et l'habilitation et la machine peut être chargée.
    await waitForText(page, 'Évaluation supprimée', 20_000);
    await waitForText(page, 'Aucune évaluation enregistrée.', 20_000);
    await waitForText(page, 'Non évalué');
  });

  it("barre latérale « Évaluations » → /evaluations, fil d'Ariane « Évaluations » ; /competences y renvoie", async () => {
    await goto(page, '/');
    await clickNav(page, 'Évaluations');
    await page.waitForFunction(() => location.pathname === '/evaluations');
    await waitForText(page, 'Rédiger une évaluation');
    expect(await breadcrumbCurrent(page)).toBe('Évaluations');

    await goto(page, '/competences');
    await page.waitForFunction(() => location.pathname === '/evaluations');
    expect(await breadcrumbCurrent(page)).toBe('Évaluations');
  });
});
