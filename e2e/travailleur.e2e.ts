/**
 * E2E : création / édition d'un travailleur avec messages d'erreur sous les champs.
 *
 *  1. Ajout : nom vide, date « 03251985 » (jour/mois inversés), email sans domaine,
 *     téléphone court → messages sous les champs, la modale reste ouverte
 *  2. Correction → création ; la fiche affiche la date en JJ/MM/AAAA
 *  3. Modification section par section (lot O2) : NSS à clé fausse refusé, puis NSS valide → affiché groupé
 *  4. Début d'activité tapé caractère par caractère (JJ/MM/AAAA, jour inexistant refusé)
 *  5. Échap annule la section sans enregistrer ; confirmation avant de changer d'onglet
 */
import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import type { Page } from 'puppeteer';
import {
  clickButton,
  clickRow,
  field,
  waitForFieldValue,
  fill,
  fillAndBlur,
  goto,
  nssKey,
  openSession,
  ouvrirSection,
  pressEnterIn,
  pressEscape,
  readField,
  waitForFieldError,
  waitForModalClosed,
  waitForModalOpen,
  waitForNoFieldError,
  waitForReadField,
  waitForText,
  type Session,
} from './helpers';

/** Section refermée après enregistrement ou annulation : le focus revient à son « Modifier ». */
async function sectionFermee(page: Page, section: string): Promise<void> {
  await page.waitForFunction((id: string) => document.activeElement?.id === id, {}, `modifier-${section}`);
}

const NSS_BODY = '1850375123456';
const NSS_KEY = nssKey(NSS_BODY);
const WRONG_KEY = String(((Number(NSS_KEY) + 1) % 97) || 1).padStart(2, '0');

describe('Travailleur — formulaires et erreurs (E2E)', { timeout: 180_000 }, () => {
  let s: Session;
  let page: Page;

  beforeAll(async () => {
    s = await openSession();
    page = s.page;
  }, 90_000);

  afterAll(async () => {
    await s?.close();
  });

  it('refuse un formulaire vide puis des saisies invalides, avec un message sous chaque champ', async () => {
    await goto(page, '/travailleurs');
    await clickButton(page, 'Ajouter un travailleur');
    await waitForModalOpen(page);

    // Entrée sur le formulaire vide → nom et prénom obligatoires.
    await pressEnterIn(page, 'Nom');
    expect(await waitForFieldError(page, 'Nom', 'Le nom est obligatoire')).toContain('Ex. Dupont');
    await waitForFieldError(page, 'Prénom', 'Le prénom est obligatoire');

    // Date tapée au format américain MMJJAAAA : le composant insère les « / ».
    await fill(page, 'Date de naissance', '03251985');
    await waitForFieldValue(page, 'Date de naissance', '03/25/1985');
    const dateErr = await waitForFieldError(page, 'Date de naissance', 'Jour et mois semblent inversés');
    expect(dateErr).toContain('25/03/1985');

    await fill(page, 'Email', 'jean.dupont@clinique');
    await waitForFieldError(page, 'Email', 'il manque le domaine');

    await fill(page, 'Téléphone', '06 12 34');
    await waitForFieldError(page, 'Téléphone', 'Numéro de téléphone incomplet');

    // Nouvelle tentative : toujours refusée, la modale reste ouverte.
    await pressEnterIn(page, 'Téléphone');
    await waitForFieldError(page, 'Nom', 'Le nom est obligatoire');
    await waitForText(page, 'Ajouter un travailleur');
  });

  it('accepte le formulaire corrigé et affiche la date en JJ/MM/AAAA sur la fiche', async () => {
    await fill(page, 'Nom', 'Durand');
    await waitForNoFieldError(page, 'Nom');
    await fill(page, 'Prénom', 'Claire');
    await fill(page, 'Date de naissance', '25031985');
    await waitForNoFieldError(page, 'Date de naissance');
    await fill(page, 'Email', 'Claire.Durand@Clinique.fr');
    await waitForNoFieldError(page, 'Email');
    await fillAndBlur(page, 'Téléphone', '0612345678');
    await waitForNoFieldError(page, 'Téléphone');
    await waitForFieldValue(page, 'Téléphone', '06 12 34 56 78');

    await pressEnterIn(page, 'Prénom');
    await waitForModalClosed(page);
    await waitForText(page, 'Claire');

    await clickRow(page, 'Durand');
    await waitForText(page, 'Claire Durand');
    await waitForReadField(page, 'Date de naissance', '25/03/1985');
    expect(await readField(page, 'Email')).toBe('claire.durand@clinique.fr');
    expect(await readField(page, 'Téléphone')).toBe('06 12 34 56 78');
  });

  it('refuse un NSS à clé fausse en modification, puis enregistre un NSS valide affiché groupé', async () => {
    // Lot O2 : chaque section de la fiche a son propre « Modifier ».
    await ouvrirSection(page, 'suivi', 'travailleur-numeroSecuriteSociale');
    await fill(page, 'N° sécurité sociale', `${NSS_BODY}${WRONG_KEY}`);
    await pressEnterIn(page, 'N° sécurité sociale');
    await waitForFieldError(page, 'N° sécurité sociale', 'La clé du n° de sécurité sociale');
    await waitForText(page, 'Certains champs sont à corriger');

    await fill(page, 'N° sécurité sociale', `${NSS_BODY}${NSS_KEY}`);
    await waitForNoFieldError(page, 'N° sécurité sociale');
    await pressEnterIn(page, 'N° sécurité sociale');
    await sectionFermee(page, 'suivi');
    await waitForReadField(page, 'Numéro sécurité sociale', `1 85 03 75 123 456 ${NSS_KEY}`);

    // Préremplissage : la date est réaffichée en JJ/MM/AAAA.
    await ouvrirSection(page, 'identite', 'travailleur-nom');
    await waitForFieldValue(page, 'Date de naissance', '25/03/1985');
    await fill(page, 'Lieu de naissance', 'Lyon');
    await pressEnterIn(page, 'Lieu de naissance');
    await sectionFermee(page, 'identite');

    await waitForReadField(page, 'Lieu de naissance', 'Lyon');
    expect(await readField(page, 'Date de naissance')).toBe('25/03/1985');
    expect(await readField(page, 'Numéro sécurité sociale')).toBe(`1 85 03 75 123 456 ${NSS_KEY}`);
  });

  it("saisie du début d'activité caractère par caractère : jamais de plantage, JJ/MM/AAAA partout (lot B)", async () => {
    await ouvrirSection(page, 'activite', 'travailleur-fonction');
    await fill(page, "Date de début d'activité", '');

    // Chaque frappe : la saisie partielle reste affichée telle quelle, « / » insérés.
    const attendus = ['0', '02', '02/1', '02/11', '02/11/2', '02/11/20', '02/11/201', '02/11/2016'];
    const el = await field(page, "Date de début d'activité");
    await el.focus();
    for (const [i, touche] of [...'02112016'].entries()) {
      await page.keyboard.type(touche);
      await waitForFieldValue(page, "Date de début d'activité", attendus[i]);
    }
    // Frappes au-delà de 10 caractères ignorées.
    await page.keyboard.type('99');
    await waitForFieldValue(page, "Date de début d'activité", '02/11/2016');

    // Jour inexistant : message en français sous le champ, section toujours ouverte.
    await fill(page, "Date de début d'activité", '31022016');
    await pressEnterIn(page, "Date de début d'activité");
    await waitForFieldError(page, "Date de début d'activité", "n'existe pas dans le calendrier");
    await waitForText(page, 'Certains champs sont à corriger');

    await fill(page, "Date de début d'activité", '02112016');
    await waitForNoFieldError(page, "Date de début d'activité");
    await pressEnterIn(page, "Date de début d'activité");
    await sectionFermee(page, 'activite');

    await waitForReadField(page, "Date de début d'activité", '02/11/2016');
    expect(await readField(page, 'Date de naissance')).toBe('25/03/1985');
    await waitForText(page, 'Depuis 2016');
  });

  it('Échap annule la section ouverte sans enregistrer', async () => {
    await ouvrirSection(page, 'identite', 'travailleur-nom');
    await fill(page, 'Lieu de naissance', 'Marseille');
    await pressEscape(page);
    await sectionFermee(page, 'identite');
    expect(await readField(page, 'Lieu de naissance')).toBe('Lyon');
  });

  it("modifications non enregistrées : confirmation avant de changer d'onglet", async () => {
    await ouvrirSection(page, 'coordonnees', 'travailleur-email');
    await fill(page, 'Email', 'autre@clinique.fr');
    await clickButton(page, 'Habilitation', { exact: true });
    await waitForText(page, 'Les modifications de « Coordonnées » ne sont pas enregistrées.');
    await clickButton(page, "Abandonner et ouvrir l'onglet « Habilitation »", { exact: true });
    await waitForText(page, "Items d'habilitation");
    await clickButton(page, 'Données personnelles', { exact: true });
    await waitForReadField(page, 'Email', 'claire.durand@clinique.fr');
  });
});
