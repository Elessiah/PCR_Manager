/**
 * E2E : page « Paramètres » (lot W2), en mode mock (Windows Hello actif au départ).
 *
 *  1. Lien « Paramètres » de la barre latérale, près de la déconnexion.
 *  2. Section « Sauvegarde » : aucune sauvegarde → rappel non bloquant.
 *  3. Section « Connexion » : la seule méthode ne peut pas être retirée ; ajout du code TOTP
 *     après confirmation par Windows Hello, puis retrait de Windows Hello confirmé par le code.
 *  4. Section « Écran » (lot W5) : exclusion des captures cochée par défaut, décochée avec
 *     avertissement, puis recochée ; le réglage relu après un changement de page.
 */
import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import type { Page } from 'puppeteer';
import { clickButton, clickNav, openSession, waitForText, type Session } from './helpers';

async function boutonsRetirer(page: Page): Promise<boolean[]> {
  return page.evaluate(() =>
    Array.from(document.querySelectorAll('section button'))
      .filter(b => b.textContent?.trim() === 'Retirer')
      .map(b => (b as HTMLButtonElement).disabled));
}

async function saisirCode(page: Page, label: string, code: string): Promise<void> {
  const champ = await page.waitForSelector(`input[aria-label="${label}"]`);
  await champ!.type(code);
}

describe('Paramètres (lot W2)', () => {
  let session: Session;
  let page: Page;

  beforeAll(async () => {
    session = await openSession();
    page = session.page;
  });

  afterAll(async () => {
    await session?.close();
  });

  it('ouvre la page depuis la barre latérale et affiche le rappel de sauvegarde', async () => {
    await clickNav(page, 'Paramètres');
    await waitForText(page, 'Connexion');
    await waitForText(page, 'Dernière sauvegarde : aucune');
    await waitForText(page, 'Pensez à faire une sauvegarde chiffrée');
  });

  it('la seule méthode active ne peut pas être retirée', async () => {
    await waitForText(page, 'Active : code PIN, visage ou empreinte Windows.');
    expect(await boutonsRetirer(page)).toEqual([true]);
  });

  it('ajoute le code TOTP après confirmation par Windows Hello', async () => {
    await clickButton(page, 'Ajouter', { exact: true });
    await clickButton(page, 'Confirmer avec Windows Hello');
    await page.waitForFunction(() => location.pathname === '/totp-setup');
    await saisirCode(page, 'Code à 6 chiffres', '123456');
    await page.waitForFunction(() => location.pathname === '/parametres');
    await waitForText(page, 'Reconfigurer le code TOTP');
    expect(await boutonsRetirer(page)).toEqual([false, false]);
  });

  it('retire Windows Hello après confirmation par le code TOTP', async () => {
    await page.evaluate(() => {
      const b = Array.from(document.querySelectorAll('section button')).find(x => x.textContent?.trim() === 'Retirer');
      (b as HTMLButtonElement).click();
    });
    await waitForText(page, 'Confirmez votre identité');
    await saisirCode(page, 'Code TOTP à 6 chiffres', '654321');
    await waitForText(page, 'Windows Hello est retiré.');
    // Liste des méthodes relue : seul le code TOTP reste, son retrait est désactivé.
    await page.waitForFunction(() => Array.from(document.querySelectorAll('section button')).some(b => b.textContent?.trim() === 'Activer'));
    expect(await boutonsRetirer(page)).toEqual([true]);
  });

  it('Écran : décoche puis recoche le masquage des captures, gardé après navigation', async () => {
    const SEL = 'input[type="checkbox"][aria-describedby="captures-ecran-aide"]';
    const etat = () => page.$eval(SEL, e => (e as HTMLInputElement).checked);
    expect(await etat()).toBe(true);
    await page.focus(SEL);
    await page.keyboard.press('Space');
    await waitForText(page, "Les captures et le partage d'écran montrent les données affichées par PCR Manager.");
    expect(await etat()).toBe(false);
    // Le focus clavier reste sur la case après le changement.
    expect(await page.$eval(SEL, e => e === document.activeElement)).toBe(true);
    await clickNav(page, 'Travailleurs');
    await clickNav(page, 'Paramètres');
    await waitForText(page, "Les captures et le partage d'écran montrent les données affichées par PCR Manager.");
    expect(await etat()).toBe(false);
    await page.click(SEL);
    await page.waitForFunction(() => !document.body.innerText.includes("Les captures et le partage d'écran montrent"));
    expect(await etat()).toBe(true);
  });
});
