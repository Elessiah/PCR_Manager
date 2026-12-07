/**
 * E2E : appareils — création, vérification annuelle, contrôle qualité externe.
 *
 *  - désignation obligatoire, date de mise en service future refusée, doublon de n° de série refusé ;
 *  - VT interne (saisie simple) : date future refusée, échéance = réalisation + 1 an ;
 *  - CQ externe → EXACTEMENT 3 contrôles internes, échéances en chaîne (lot H) ;
 *  - badge global « À compléter » tant qu'une vérification n'est pas saisie ;
 *  - lot H : grille de VT interne avec un élément « À réaliser » puis « Marquer comme fait »,
 *    panne avec suggestion de type (onglet Maintenances).
 */
import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import type { Page } from 'puppeteer';
import {
  settle,
  addDaysIso,
  addMonthsIso,
  clickButton,
  clickRow,
  expectedStatus,
  fill,
  fillDate,
  goto,
  headerBadge,
  isoToFr,
  isoToKeys,
  openSession,
  ouvrirSection,
  pressEnterIn,
  pressEscape,
  todayIso,
  waitForFieldError,
  waitForFieldHint,
  waitForHeaderBadge,
  waitForModalClosed,
  waitForModalOpen,
  waitForNoFieldError,
  waitForReadField,
  waitForText,
  type Session,
} from './helpers';

const TODAY = todayIso();
const VERIF_DATE = addMonthsIso(TODAY, -1);
/** Appareil B : mis en service il y a 2 mois, sans contrôle (échéances déduites, lot H). */
const MISE_EN_SERVICE = addMonthsIso(TODAY, -2);

/** Lignes « Contrôle qualité … interne » affichées sur la fiche. */
async function internesAffiches(page: Page): Promise<string[]> {
  return page.evaluate(() =>
    Array.from(document.querySelectorAll('div.font-medium'))
      .map(d => d.textContent?.trim() ?? '')
      .filter(t => /^Contrôle qualité (partiel|complet) interne/.test(t)),
  );
}

/** Échéances (JJ/MM/AAAA) des contrôles internes affichés, dans l'ordre. */
async function echeancesInternes(page: Page): Promise<string[]> {
  return page.evaluate(() =>
    Array.from(document.querySelectorAll('div.font-medium'))
      .filter(d => /^Contrôle qualité (partiel|complet) interne/.test(d.textContent?.trim() ?? ''))
      .map(d => {
        const row = d.parentElement?.parentElement;
        return /\d{2}\/\d{2}\/\d{4}/.exec((row as HTMLElement | null)?.innerText ?? '')?.[0] ?? '';
      }),
  );
}

/** Ouvre un onglet de la fiche appareil (Informations / Contrôles / Maintenances). */
async function ouvrirOnglet(page: Page, id: 'informations' | 'controles' | 'maintenances'): Promise<void> {
  await page.waitForSelector(`#onglet-${id}`);
  await page.click(`#onglet-${id}`);
  await page.waitForFunction((i: string) => document.getElementById(`onglet-${i}`)?.getAttribute('aria-selected') === 'true', {}, id);
}

/** Échéances du cycle CQ en chaîne à partir d'un CQ externe (internes non réalisés). */
function chaine(externe: string): string[] {
  const d1 = addMonthsIso(externe, 3);
  const d2 = addMonthsIso(d1, 3);
  return [d1, d2, addMonthsIso(d2, 3)];
}

/** Compteur de la page Actions dans la barre latérale. */
async function compteurActions(page: Page): Promise<number> {
  return page.evaluate(() => {
    const lien = Array.from(document.querySelectorAll('nav a')).find(a => a.textContent?.includes('Actions'));
    return Number(lien?.querySelector('span.tabular-nums')?.textContent ?? 0);
  });
}

/** Première échéance interne en ISO. */
async function premiereEcheanceInterne(page: Page): Promise<string | null> {
  const [first] = await echeancesInternes(page);
  if (!first) return null;
  const [d, m, y] = first.split('/');
  return `${y}-${m}-${d}`;
}

describe('Appareil — création, vérifications et contrôles qualité (E2E)', { timeout: 180_000 }, () => {
  let s: Session;
  let page: Page;

  beforeAll(async () => {
    s = await openSession();
    page = s.page;
  }, 90_000);

  afterAll(async () => {
    await s?.close();
  });

  it('refuse une désignation vide, puis crée l\'appareil', async () => {
    await goto(page, '/appareils');
    await clickButton(page, 'Ajouter un appareil');
    await waitForModalOpen(page);

    await pressEnterIn(page, 'Désignation');
    await waitForFieldError(page, 'Désignation', 'La désignation est obligatoire');

    await fill(page, 'Désignation', 'Arceau E2E A');
    await waitForNoFieldError(page, 'Désignation');
    await fill(page, 'Numéro de série', 'SN-E2E-001');
    await pressEnterIn(page, 'Désignation');
    await waitForModalClosed(page);
    await waitForText(page, 'Arceau E2E A');
  });

  it('refuse un n° de série déjà utilisé (casse ignorée) et une date de mise en service future', async () => {
    await clickButton(page, 'Ajouter un appareil');
    await waitForModalOpen(page);
    await fill(page, 'Désignation', 'Arceau E2E B');
    await fill(page, 'Date de mise en service', isoToKeys(addDaysIso(TODAY, 1)));
    await pressEnterIn(page, 'Désignation');
    await waitForFieldError(page, 'Date de mise en service', 'ne peut pas être dans le futur');
    await fill(page, 'Date de mise en service', isoToKeys(MISE_EN_SERVICE));
    await waitForNoFieldError(page, 'Date de mise en service');
    await fill(page, 'Numéro de série', 'sn-e2e-001');
    await pressEnterIn(page, 'Numéro de série');
    await waitForFieldError(page, 'Numéro de série', 'déjà utilisé par l\'appareil « Arceau E2E A »');

    await fill(page, 'Numéro de série', 'SN-E2E-002');
    await waitForNoFieldError(page, 'Numéro de série');
    await pressEnterIn(page, 'Numéro de série');
    await waitForModalClosed(page);
    await waitForText(page, 'Arceau E2E B');
  });

  it('fiche : caractéristiques modifiées en place, n° de série en double refusé (lot O2)', async () => {
    await clickRow(page, 'Arceau E2E A');
    await ouvrirSection(page, 'caracteristiques', 'app-tensionNominaleKv');
    await fill(page, 'Tension nominale (kV)', '125');
    await pressEnterIn(page, 'Tension nominale (kV)');
    // Section refermée : le focus revient à son bouton « Modifier ».
    await page.waitForFunction(() => document.activeElement?.id === 'modifier-caracteristiques');
    await waitForReadField(page, 'Tension nominale (kV)', '125 kV');

    await ouvrirSection(page, 'generales', 'app-designation');
    await fill(page, 'Numéro de série', 'sn-e2e-002');
    await pressEnterIn(page, 'Numéro de série');
    await waitForFieldError(page, 'Numéro de série', "déjà utilisé par l'appareil « Arceau E2E B »");
    await pressEscape(page);
    await page.waitForFunction(() => document.activeElement?.id === 'modifier-generales');
    await waitForReadField(page, 'Numéro de série', 'SN-E2E-001');
  });

  it('badge « À compléter » sur une fiche sans aucune vérification', async () => {
    await ouvrirOnglet(page, 'controles');
    await waitForText(page, 'Vérification technique interne');
    await waitForHeaderBadge(page, 'À compléter');
  });

  it('VT interne en saisie simple : date future refusée, échéance à +1 an', async () => {
    await clickButton(page, 'Saisie simple', { exact: true });
    await waitForText(page, 'saisie simple');

    // Préremplie à aujourd'hui → échéance dans 1 an.
    await waitForFieldHint(page, 'Date de réalisation', `Prochaine échéance : ${isoToFr(addMonthsIso(TODAY, 12))}`);

    await fill(page, 'Date de réalisation', isoToKeys(addDaysIso(TODAY, 1)));
    await pressEnterIn(page, 'Date de réalisation');
    await waitForFieldError(page, 'Date de réalisation', 'ne peut pas être dans le futur');
    await waitForText(page, 'saisie simple');

    await fill(page, 'Date de réalisation', isoToKeys(VERIF_DATE));
    await waitForNoFieldError(page, 'Date de réalisation');
    const hint = await waitForFieldHint(page, 'Date de réalisation', `Prochaine échéance : ${isoToFr(addMonthsIso(VERIF_DATE, 12))}`);
    expect(hint).toContain('réalisation + 1 an');

    await pressEnterIn(page, 'Date de réalisation');
    await waitForModalClosed(page);
    await waitForText(page, isoToFr(addMonthsIso(VERIF_DATE, 12)));

    // Triennale et CQ externe toujours absents → « À compléter ».
    await waitForHeaderBadge(page, 'À compléter');
  });

  it('Échap ferme la modale CQ externe sans rien créer', async () => {
    await clickButton(page, 'Saisir CQ externe');
    await waitForText(page, 'Nouveau contrôle qualité externe');
    await pressEscape(page);
    await waitForModalClosed(page);
    expect(await internesAffiches(page)).toEqual([]);
  });

  it('CQ externe → exactement 3 contrôles internes (partiel 3 mois, complet 6 mois, partiel 9 mois)', async () => {
    await clickButton(page, 'Saisir CQ externe');
    await waitForText(page, 'Nouveau contrôle qualité externe');
    const hint = await waitForFieldHint(page, 'Date de réalisation', 'Contrôles internes planifiés automatiquement');
    expect(hint).toContain(isoToFr(chaine(TODAY)[0]));

    await pressEnterIn(page, 'Date de réalisation');
    await waitForModalClosed(page);
    await waitForText(page, 'Contrôle qualité externe — point de départ du cycle');
    await page.waitForFunction(() => document.body.innerText.includes('Saisir la réalisation'));
    // Laisse le temps à un éventuel doublon (trigger + front) d'apparaître.
    await settle(page);

    const internes = await internesAffiches(page);
    expect(internes, `contrôles internes affichés : ${JSON.stringify(internes)}`).toHaveLength(3);
    expect(internes[0]).toContain('partiel interne (3 mois)');
    expect(internes[1]).toContain('complet interne (6 mois)');
    expect(internes[2]).toContain('partiel interne (9 mois)');

    // VT externe jamais saisie : jamais « À jour ». Si le 1er CQ interne tombe dans le rappel
    // de 2 mois (lot H), le pire statut (« À prévoir ») l'emporte sur « À compléter ».
    const premier = await premiereEcheanceInterne(page);
    const attendu = expectedStatus(premier, 2) === 'À prévoir' ? 'À prévoir' : 'À compléter';
    await waitForHeaderBadge(page, attendu);
    expect(await headerBadge(page)).not.toBe('À jour');
  });

  it('échéances des contrôles internes en chaîne : chacune 3 mois après la précédente (y compris en fin de mois)', async () => {
    const dates = await echeancesInternes(page);
    // Référence : arithmétique calendaire de l'UI (addMonthsIso, jour borné à la fin du mois).
    const attendues = chaine(TODAY).map(isoToFr);
    expect(dates, `échéances affichées ${JSON.stringify(dates)} ≠ attendues ${JSON.stringify(attendues)}`).toEqual(attendues);
  });

  it('les 3 contrôles internes persistent après rechargement', async () => {
    await page.reload({ waitUntil: 'load' });
    await waitForText(page, 'Contrôle qualité externe — point de départ du cycle');
    await settle(page);
    expect(await internesAffiches(page)).toHaveLength(3);
  });

  it('saisie de la réalisation d’un contrôle interne (date, réalisé par, résultat), toujours 3 internes', async () => {
    // Premier interne du cycle (partiel 3 mois) ; clic DOM : la ligne peut être sous le pli.
    await page.waitForFunction(() => Array.from(document.querySelectorAll('button')).some(b => b.textContent?.trim() === 'Saisir la réalisation'));
    await page.evaluate(() => {
      Array.from(document.querySelectorAll('button')).find(b => b.textContent?.trim() === 'Saisir la réalisation')!.click();
    });
    await waitForModalOpen(page);
    await waitForText(page, 'Contrôle qualité partiel interne (3 mois)');
    await fill(page, 'Réalisé par', 'J. Martin');
    await fill(page, 'Résultat / observations', 'Conforme');
    await pressEnterIn(page, 'Réalisé par');
    await waitForModalClosed(page);
    await waitForText(page, `Réalisé le ${isoToFr(TODAY)}`);
    await settle(page);
    expect(await internesAffiches(page)).toHaveLength(3);
    // Les deux autres restent à saisir.
    const restants = await page.evaluate(() => Array.from(document.querySelectorAll('button')).filter(b => b.textContent?.trim() === 'Saisir la réalisation').length);
    expect(restants).toBe(2);
  });

  it('suppression du CQ externe : confirmation, internes réalisés conservés, ancien cycle et compteurs à jour', async () => {
    // Ancien CQ externe (il y a 5 mois) : interne 3 mois en retard, 6 mois à prévoir, mais hors cycle courant.
    const ancien = addMonthsIso(TODAY, -5);
    await page.evaluate(() => (document.getElementById('cq-saisir-externe-btn') as HTMLButtonElement).click());
    await waitForText(page, 'Nouveau contrôle qualité externe');
    await fillDate(page, 'Date de réalisation', ancien);
    await pressEnterIn(page, 'Date de réalisation');
    await waitForModalClosed(page);
    // Lot R : l'ancien cycle (externe + 3 internes) est dans l'onglet « Historique ».
    await waitForText(page, "Voir tout l'historique (4 plus anciennes)");
    const avant = await compteurActions(page);

    await page.evaluate((label: string) => {
      (document.querySelector(`button[aria-label="${label}"]`) as HTMLButtonElement).click();
    }, `Supprimer le contrôle qualité externe du ${isoToFr(TODAY)}`);
    await waitForText(page, 'Ses 2 contrôles internes non réalisés seront supprimés.');
    await waitForText(page, "Son contrôle interne réalisé sera conservé, détaché, dans l'onglet « Historique »");
    await waitForText(page, `Le contrôle externe du ${isoToFr(ancien)} redevient la référence du cycle`);
    await page.evaluate(() => {
      Array.from(document.querySelectorAll('button')).find(b => b.textContent?.trim() === 'Confirmer la suppression')!.click();
    });

    await waitForText(page, `Dernier contrôle externe : ${isoToFr(ancien)}`);
    await waitForText(page, "Voir tout l'historique (1 plus ancienne)");
    expect(await internesAffiches(page)).toHaveLength(3);
    // Les internes de l'ancien cycle (en retard + à prévoir) comptent à nouveau.
    await page.waitForFunction(
      (n: number) => {
        const lien = Array.from(document.querySelectorAll('nav a')).find(a => a.textContent?.includes('Actions'));
        return Number(lien?.querySelector('span.tabular-nums')?.textContent ?? 0) === n;
      },
      { timeout: 10_000 },
      // +2 internes de l'ancien cycle (en retard, à prévoir) ; −1 « Rapport manquant » du CQ externe supprimé.
      avant + 1,
    );
    await goto(page, '/actions');
    await waitForText(page, 'Contrôle qualité partiel interne (3 mois)');
  });
  it('CQ externe « Réalisé » sans date : « Date à compléter », saisie de la date, compteurs inchangés', async () => {
    // État hérité (ancienne saisie) : le CQ externe courant devient « Réalisé » sans date.
    const ancien = addMonthsIso(TODAY, -5);
    await page.evaluate((iso: string) => {
      const raw = JSON.parse(sessionStorage.getItem('pcr-dev-mock-store')!);
      const externe = raw.controles.find((c: { type_: string; date_realisation: string | null }) => c.type_ === 'externe' && (c.date_realisation ?? '').startsWith(iso));
      externe.date_realisation = null;
      sessionStorage.setItem('pcr-dev-mock-store', JSON.stringify(raw));
    }, ancien);
    // Le test précédent finit sur la page Actions : retour à la fiche de l'appareil.
    await goto(page, '/appareils');
    await clickRow(page, 'Arceau E2E A');
    await ouvrirOnglet(page, 'controles');
    await waitForText(page, 'Contrôle qualité externe — point de départ du cycle');
    await waitForText(page, 'Date à compléter');
    await waitForText(page, `Contrôle externe réalisé, date non saisie (échéance le ${isoToFr(ancien)})`);
    const avant = await compteurActions(page);

    await page.evaluate(() => {
      (document.querySelector('button[aria-label^="Compléter la date : contrôle qualité externe"]') as HTMLButtonElement).click();
    });
    await waitForModalOpen(page);
    await waitForText(page, 'Compléter la date du contrôle externe');
    await fillDate(page, 'Date de réalisation', addDaysIso(ancien, -2));
    await pressEnterIn(page, 'Date de réalisation');
    await waitForModalClosed(page);

    await waitForText(page, `Dernier contrôle externe : ${isoToFr(addDaysIso(ancien, -2))}`);
    expect(await page.evaluate(() => document.body.innerText.includes('Date à compléter'))).toBe(false);
    expect(await compteurActions(page)).toBe(avant);
  });

  it('appareil mis en service sans contrôle : échéances déduites de la date de mise en service', async () => {
    await goto(page, '/appareils');
    await clickRow(page, 'Arceau E2E B');
    await waitForText(page, `Mise en service`);
    await waitForText(page, isoToFr(MISE_EN_SERVICE));
    await ouvrirOnglet(page, 'controles');
    // 1re VT interne à +1 an, VT externe à +3 ans, 1er CQ externe à +12 mois.
    await waitForText(page, isoToFr(addMonthsIso(MISE_EN_SERVICE, 12)));
    await waitForText(page, isoToFr(addMonthsIso(MISE_EN_SERVICE, 36)));
    // Rien n'a encore été réalisé, échéances lointaines : « À venir », pas « À jour » (07/12/2026).
    await waitForHeaderBadge(page, 'À venir');
  });

  it('VT interne par la grille : un élément « À réaliser » devient une action, puis « Marquer comme fait »', async () => {
    await clickButton(page, 'Remplir la grille');
    await waitForText(page, 'Vérification technique interne — grille');
    const saisir = async (id: string, texte: string) => {
      // Champs vides (première grille de l'appareil, sans lieu d'utilisation).
      await page.type(`#vtg-${id}`, texte);
    };
    await saisir('intervenant', 'PCR E2E');
    await saisir('salle', 'Salle E2E');
    await saisir('detecteur_marque', 'Marque D');
    await saisir('detecteur_type', 'Chambre');
    await saisir('detecteur_numero', 'DET-1');
    await fill(page, "Date d'étalonnage", isoToKeys(addMonthsIso(TODAY, -3)));
    await saisir('reglage_distance', '1 m');
    await saisir('reglage_mode', 'Scopie');
    await saisir('reglage_kv', '70');
    await saisir('reglage_ma', '2,5');
    for (const champ of ['dose_1m', 'dose_paravent', 'dose_poste_commande', 'dose_salle_reveil']) await saisir(champ, '0,5');
    // Tout « Conforme » sauf les affichages, « À réaliser ».
    await page.evaluate(() => {
      for (const groupe of Array.from(document.querySelectorAll('[role="radiogroup"]'))) {
        const ar = groupe.getAttribute('aria-label')?.startsWith('Affichages');
        const radio = Array.from(groupe.querySelectorAll('input[type="radio"]')).find(r => r.getAttribute('aria-label')?.startsWith(ar ? 'À réaliser' : 'Conforme'));
        (radio as HTMLInputElement).click();
      }
    });
    await clickButton(page, 'Enregistrer la vérification', { exact: true });
    await waitForModalClosed(page);
    await waitForText(page, '7 C · 0 NC · 1 AR');
    await waitForText(page, 'Exporter en PDF');
    // Élément ouvert : « À prévoir » sur l'appareil, et une action dans la page Actions.
    await waitForHeaderBadge(page, 'À prévoir');
    const avant = await compteurActions(page);

    await page.evaluate(() => (document.querySelector('button[aria-label^="Marquer comme fait :"]') as HTMLButtonElement).click());
    await waitForModalOpen(page);
    await fill(page, 'Commentaire', 'Affichage reposé');
    await pressEnterIn(page, 'Date de réalisation');
    await waitForModalClosed(page);
    await page.waitForFunction(() => !document.querySelector('button[aria-label^="Marquer comme fait :"]'));
    // AR fait ; VT externe et CQ jamais réalisés : « À venir » (décision du 07/12/2026).
    await waitForHeaderBadge(page, 'À venir');
    await page.waitForFunction(
      (n: number) => {
        const lien = Array.from(document.querySelectorAll('nav a')).find(a => a.textContent?.includes('Actions'));
        return Number(lien?.querySelector('span.tabular-nums')?.textContent ?? 0) === n;
      },
      { timeout: 10_000 },
      avant - 1,
    );
  });

  it('panne : le type déjà saisi est proposé en suggestion (casse et blancs ignorés)', async () => {
    await ouvrirOnglet(page, 'maintenances');
    await clickButton(page, 'Déclarer une panne');
    await waitForText(page, 'Nouvelle panne');
    await fill(page, 'Type de panne', 'Défaut du tube');
    await fill(page, 'Constat', 'Arrêt en cours d\'examen');
    await pressEnterIn(page, 'Type de panne');
    await waitForModalClosed(page);
    await waitForText(page, 'Défaut du tube');
    await waitForText(page, "Bon d'intervention manquant");

    await clickButton(page, 'Déclarer une panne');
    await waitForText(page, 'Nouvelle panne');
    await page.waitForFunction(() =>
      Array.from(document.querySelectorAll('#panne-types option')).map(o => o.getAttribute('value')).join('|') === 'Défaut du tube');
    await pressEscape(page);
    await waitForModalClosed(page);
  });
});
