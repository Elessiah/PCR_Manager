/**
 * E2E : appareils — création, vérification annuelle, contrôle qualité externe.
 *
 *  - désignation obligatoire, année « 19 » refusée, doublon de n° de série refusé ;
 *  - vérification annuelle : date future refusée, échéance proposée = réalisation + 12 mois ;
 *  - CQ externe → EXACTEMENT 3 contrôles internes (régression : 6 affichés) ;
 *  - badge global « À compléter » tant qu'une vérification n'est pas saisie.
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
  pressEnterIn,
  pressEscape,
  todayIso,
  waitForFieldError,
  waitForFieldHint,
  waitForHeaderBadge,
  waitForModalClosed,
  waitForModalOpen,
  waitForNoFieldError,
  waitForText,
  type Session,
} from './helpers';

const TODAY = todayIso();
const VERIF_DATE = addMonthsIso(TODAY, -1);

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

  it('refuse une désignation vide et une année sur 2 chiffres, puis crée l\'appareil', async () => {
    await goto(page, '/appareils');
    await clickButton(page, 'Ajouter un appareil');
    await waitForModalOpen(page);

    await pressEnterIn(page, 'Désignation');
    await waitForFieldError(page, 'Désignation', 'La désignation est obligatoire');

    await fill(page, 'Désignation', 'Arceau E2E A');
    await waitForNoFieldError(page, 'Désignation');
    await fill(page, 'Numéro de série', 'SN-E2E-001');
    await fill(page, 'Année de mise en service', '19');
    await waitForFieldError(page, 'Année de mise en service', "Indiquez l'année sur 4 chiffres");
    await pressEnterIn(page, 'Année de mise en service');
    await waitForText(page, 'Ajouter un appareil');

    await fill(page, 'Année de mise en service', '2019');
    await waitForNoFieldError(page, 'Année de mise en service');
    await pressEnterIn(page, 'Désignation');
    await waitForModalClosed(page);
    await waitForText(page, 'Arceau E2E A');
  });

  it('refuse un n° de série déjà utilisé (casse ignorée)', async () => {
    await clickButton(page, 'Ajouter un appareil');
    await waitForModalOpen(page);
    await fill(page, 'Désignation', 'Arceau E2E B');
    await fill(page, 'Numéro de série', 'sn-e2e-001');
    await pressEnterIn(page, 'Numéro de série');
    await waitForFieldError(page, 'Numéro de série', 'déjà utilisé par l\'appareil « Arceau E2E A »');

    await fill(page, 'Numéro de série', 'SN-E2E-002');
    await waitForNoFieldError(page, 'Numéro de série');
    await pressEnterIn(page, 'Numéro de série');
    await waitForModalClosed(page);
    await waitForText(page, 'Arceau E2E B');
  });

  it('badge « À compléter » sur une fiche sans aucune vérification', async () => {
    await clickRow(page, 'Arceau E2E A');
    await waitForText(page, 'Vérification annuelle interne');
    await waitForHeaderBadge(page, 'À compléter');
  });

  it('vérification annuelle : date future refusée, échéance proposée à +12 mois', async () => {
    await clickButton(page, 'Saisir', { exact: true });
    await waitForText(page, 'Nouvelle vérification technique');

    // Préremplie à aujourd'hui → échéance proposée dans 12 mois.
    await waitForFieldHint(page, 'Date de réalisation', `Prochaine échéance proposée : ${isoToFr(addMonthsIso(TODAY, 12))}`);

    await fill(page, 'Date de réalisation', isoToKeys(addDaysIso(TODAY, 1)));
    await pressEnterIn(page, 'Date de réalisation');
    await waitForFieldError(page, 'Date de réalisation', 'ne peut pas être dans le futur');
    await waitForText(page, 'Nouvelle vérification technique');

    await fill(page, 'Date de réalisation', isoToKeys(VERIF_DATE));
    await waitForNoFieldError(page, 'Date de réalisation');
    const hint = await waitForFieldHint(page, 'Date de réalisation', `Prochaine échéance proposée : ${isoToFr(addMonthsIso(VERIF_DATE, 12))}`);
    expect(hint).toContain('réalisation + 12 mois');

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

  let annonces: string[] = [];

  it('CQ externe → exactement 3 contrôles internes (partiel 3 mois, complet 6 mois, partiel 9 mois)', async () => {
    await clickButton(page, 'Saisir CQ externe');
    await waitForText(page, 'Nouveau contrôle qualité externe');
    const hint = await waitForFieldHint(page, 'Date de réalisation', 'Contrôles internes planifiés automatiquement');
    annonces = hint.match(/\d{2}\/\d{2}\/\d{4}/g) ?? [];
    expect(annonces).toHaveLength(3);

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

    // Triennale jamais saisie : jamais « À jour ». Si le 1er CQ interne tombe dans le seuil
    // d'alerte de 3 mois, le pire statut (« À prévoir ») l'emporte sur « À compléter ».
    const premier = await premiereEcheanceInterne(page);
    const attendu = expectedStatus(premier, 3) === 'À prévoir' ? 'À prévoir' : 'À compléter';
    await waitForHeaderBadge(page, attendu);
    expect(await headerBadge(page)).not.toBe('À jour');
  });

  it('échéances des contrôles internes = dates annoncées dans la modale (y compris en fin de mois)', async () => {
    const dates = await echeancesInternes(page);
    // Référence : arithmétique calendaire de l'UI (addMonthsIso, jour borné à la fin du mois).
    const attendues = [3, 6, 9].map(m => isoToFr(addMonthsIso(TODAY, m)));
    expect(annonces, 'dates annoncées dans l\'aide de la modale').toEqual(attendues);
    expect(dates, `échéances affichées ${JSON.stringify(dates)} ≠ annoncées ${JSON.stringify(annonces)}`).toEqual(annonces);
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
    await waitForText(page, 'Historique (1 cycle précédent)');
    const avant = await compteurActions(page);

    await page.evaluate((label: string) => {
      (document.querySelector(`button[aria-label="${label}"]`) as HTMLButtonElement).click();
    }, `Supprimer le contrôle qualité externe du ${isoToFr(TODAY)}`);
    await waitForText(page, 'Ses 2 contrôles internes non réalisés seront supprimés.');
    await waitForText(page, "Son contrôle interne réalisé sera conservé dans l'historique");
    await waitForText(page, `Le contrôle externe du ${isoToFr(ancien)} redevient la référence du cycle`);
    await page.evaluate(() => {
      Array.from(document.querySelectorAll('button')).find(b => b.textContent?.trim() === 'Confirmer la suppression')!.click();
    });

    await waitForText(page, `Dernier contrôle externe : ${isoToFr(ancien)}`);
    await waitForText(page, 'Historique (1 contrôle détaché)');
    expect(await internesAffiches(page)).toHaveLength(3);
    // Les internes de l'ancien cycle (en retard + à prévoir) comptent à nouveau.
    await page.waitForFunction(
      (n: number) => {
        const lien = Array.from(document.querySelectorAll('nav a')).find(a => a.textContent?.includes('Actions'));
        return Number(lien?.querySelector('span.tabular-nums')?.textContent ?? 0) === n;
      },
      { timeout: 10_000 },
      avant + 2,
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
});
