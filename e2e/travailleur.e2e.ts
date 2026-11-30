/**
 * E2E : création / édition d'un travailleur avec messages d'erreur sous les champs.
 *
 *  1. Ajout : nom vide, date « 03251985 » (jour/mois inversés), email sans domaine,
 *     téléphone court → messages sous les champs, la modale reste ouverte
 *  2. Correction → création ; la fiche affiche la date en JJ/MM/AAAA
 *  3. Modification : NSS à clé fausse refusé, puis NSS valide → affiché groupé
 *  4. Échap ferme la modale sans enregistrer
 */
import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import type { Page } from 'puppeteer';
import {
  clickButton,
  clickRow,
  fieldValue,
  fill,
  fillAndBlur,
  goto,
  nssKey,
  openSession,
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
    expect(await fieldValue(page, 'Date de naissance')).toBe('03/25/1985');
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
    expect(await fieldValue(page, 'Téléphone')).toBe('06 12 34 56 78');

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
    await clickButton(page, 'Modifier', { exact: true });
    await waitForText(page, 'Modifier le travailleur');
    // Préremplissage : la date est réaffichée en JJ/MM/AAAA.
    expect(await fieldValue(page, 'Date de naissance')).toBe('25/03/1985');

    await fill(page, 'N° sécurité sociale', `${NSS_BODY}${WRONG_KEY}`);
    await pressEnterIn(page, 'N° sécurité sociale');
    await waitForFieldError(page, 'N° sécurité sociale', 'La clé du n° de sécurité sociale');
    await waitForText(page, 'Modifier le travailleur');

    await fill(page, 'N° sécurité sociale', `${NSS_BODY}${NSS_KEY}`);
    await waitForNoFieldError(page, 'N° sécurité sociale');
    await fill(page, 'Lieu de naissance', 'Lyon');
    await pressEnterIn(page, 'Lieu de naissance');
    await waitForModalClosed(page);

    await waitForReadField(page, 'Numéro sécurité sociale', `1 85 03 75 123 456 ${NSS_KEY}`);
    expect(await readField(page, 'Lieu de naissance')).toBe('Lyon');
    expect(await readField(page, 'Date de naissance')).toBe('25/03/1985');
  });

  it('Échap ferme la modale de modification sans enregistrer', async () => {
    await clickButton(page, 'Modifier', { exact: true });
    await waitForText(page, 'Modifier le travailleur');
    await fill(page, 'Lieu de naissance', 'Marseille');
    await pressEscape(page);
    await waitForModalClosed(page);
    expect(await readField(page, 'Lieu de naissance')).toBe('Lyon');
  });
});
