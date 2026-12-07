/**
 * E2E : fiche établissement — SIRET et code postal.
 *
 *  - SIRET à 11 chiffres → « 14 chiffres … 11 saisis » ;
 *  - SIRET à clé de Luhn fausse → « n'existe pas » ;
 *  - code postal à 4 chiffres refusé ;
 *  - enregistrement valide avec « 732 829 320 00074 » (affiché groupé, badge « SIRET valide »).
 */
import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import type { Page } from 'puppeteer';
import {
  clickButton,
  waitForFieldValue,
  fill,
  fillAndBlur,
  goto,
  openSession,
  pressEnterIn,
  waitForFieldError,
  waitForNoFieldError,
  waitForNoText,
  waitForText,
  type Session,
} from './helpers';

describe('Établissement — SIRET et code postal (E2E)', { timeout: 180_000 }, () => {
  let s: Session;
  let page: Page;

  beforeAll(async () => {
    s = await openSession();
    page = s.page;
    await goto(page, '/etablissement');
    await waitForText(page, 'Informations administratives');
  }, 90_000);

  afterAll(async () => {
    await s?.close();
  });

  it('SIRET à 11 chiffres → message « 14 chiffres … 11 saisis »', async () => {
    // Lot O : chaque section a son propre « Modifier ».
    await (await page.waitForSelector('#modifier-identification:not([disabled])'))!.click();
    await fillAndBlur(page, 'Numéro SIRET', '73282932000');
    const err = await waitForFieldError(page, 'Numéro SIRET', '14 chiffres');
    expect(err).toContain('11 saisis');
  });

  it('SIRET à clé fausse → « n\'existe pas »', async () => {
    await fillAndBlur(page, 'Numéro SIRET', '73282932000075');
    await waitForFieldError(page, 'Numéro SIRET', "n'existe pas");
  });

  it('enregistre avec le SIRET « 732 829 320 00074 » (Entrée dans la section Identification)', async () => {
    await fillAndBlur(page, 'Numéro SIRET', '73282932000074');
    await waitForNoFieldError(page, 'Numéro SIRET');
    // Mise en forme à la sortie du champ.
    await waitForFieldValue(page, 'Numéro SIRET', '732 829 320 00074');
    await pressEnterIn(page, 'Numéro SIRET');

    await waitForText(page, 'Établissement mis à jour avec succès');
    await waitForText(page, 'SIRET valide');
    await waitForText(page, '732 829 320 00074');
    // Barre latérale : SIRET groupé.
    await waitForText(page, 'SIRET 732 829 320 00074');
    // Section refermée : le focus revient à son bouton « Modifier ».
    await page.waitForFunction(() => document.activeElement?.id === 'modifier-identification');
  });

  it('code postal à 4 chiffres refusé, enregistrement bloqué', async () => {
    await (await page.waitForSelector('#modifier-adresse:not([disabled])'))!.click();
    await fillAndBlur(page, 'Code postal', '7501');
    await waitForFieldError(page, 'Code postal', '5 chiffres');
    await pressEnterIn(page, 'Code postal');
    await waitForText(page, 'Certains champs sont à corriger');
    // Toujours en édition.
    await page.waitForFunction(() =>
      Array.from(document.querySelectorAll('button')).some(b => b.textContent?.trim() === 'Annuler'),
    );
  });

  it('enregistre un code postal valide', async () => {
    await fill(page, 'Code postal', '75015');
    await waitForNoFieldError(page, 'Code postal');
    await pressEnterIn(page, 'Code postal');

    await waitForText(page, 'Établissement mis à jour avec succès');
    await waitForNoText(page, 'Certains champs sont à corriger');
    // Lecture : code postal enregistré.
    await waitForText(page, '75015');
  });

  it('Échap annule la section ouverte', async () => {
    await (await page.waitForSelector('#modifier-adresse:not([disabled])'))!.click();
    await fill(page, 'Ville', 'Ville abandonnée');
    await page.keyboard.press('Escape');
    await page.waitForFunction(() => document.activeElement?.id === 'modifier-adresse');
    await waitForNoText(page, 'Ville abandonnée');
  });

  it("modifications non enregistrées : confirmation avant d'ouvrir une autre section", async () => {
    await (await page.waitForSelector('#modifier-adresse:not([disabled])'))!.click();
    await fill(page, 'Ville', 'Ville en cours');
    await (await page.waitForSelector('#modifier-coordonnees:not([disabled])'))!.click();
    await waitForText(page, 'Les modifications de « Adresse » ne sont pas enregistrées.');
    await clickButton(page, 'Continuer la saisie', { exact: true });
    await waitForFieldValue(page, 'Ville', 'Ville en cours');
    await (await page.waitForSelector('#modifier-coordonnees:not([disabled])'))!.click();
    await clickButton(page, 'Abandonner et modifier « Coordonnées »', { exact: true });
    await page.waitForFunction(() => document.activeElement?.id === 'etab-telephone');
    await waitForNoText(page, 'Ville en cours');
    await clickButton(page, 'Annuler', { exact: true });
  });

  it('la saisie persiste après rechargement', async () => {
    await goto(page, '/etablissement');
    await waitForText(page, '732 829 320 00074');
    await waitForText(page, '75015');
  });
});
