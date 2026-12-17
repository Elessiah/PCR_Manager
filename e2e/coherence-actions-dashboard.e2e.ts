/**
 * E2E : cohérence page Actions ↔ tableau de bord (« Échéances prioritaires » + KPI).
 *
 * Données saisies par l'UI, relatives à aujourd'hui (seuil d'alerte Actions/Dashboard : 3 mois) :
 *  - travailleur PAUL Cohérence : formation RP travailleurs échue (−1 mois), formation RP patients
 *    dans 1 mois, visite médicale dans 2 mois (visite il y a 10 mois, validité 12 mois),
 *    inscrit à la dosimétrie passive il y a 25 mois (sans échéance : jamais en retard, lot E),
 *    non inscrit à la dosimétrie opérationnelle (signalé « Non inscrit ») ;
 *  - appareil « Scanner Cohérence » : vérification technique interne échue (−1 mois),
 *    CQ externe il y a 5 mois → internes en chaîne (3 mois) à −2 mois (en retard), +1 mois
 *    (à prévoir, délai d'alerte CQ : 2 mois), +4 mois (à jour).
 *  - travailleur Marie DELAI : formation RP travailleurs dans 2 mois, délai d'alerte par défaut (1 mois).
 * Attendu : 3 « En retard », 3 « À prévoir », mêmes statuts sur les deux pages pour une même échéance,
 * KPI « En retard » = nombre d'éléments en retard ; statuts identiques sur la fiche travailleur.
 * Délai d'alerte des habilitations : par item (travailleur > établissement > défaut), comme sur la fiche ;
 * la formation de Marie DELAI est donc « À jour » partout (et non « À prévoir » via un seuil fixe de 3 mois).
 */
import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import type { Page } from 'puppeteer';
import {
  settle,
  addMonthsIso,
  clickButton,
  clickNav,
  clickRow,
  fill,
  fillDate,
  goto,
  isoToFr,
  openSession,
  pressEnterIn,
  todayIso,
  waitForModalClosed,
  waitForModalOpen,
  waitForText,
  type Session,
} from './helpers';

const TODAY = todayIso();
const TRAVAILLEUR = 'Paul COHERENCE'; // libellé « prénom nom » des actions
const APPAREIL = 'Scanner Cohérence';
const TRAVAILLEUR_DELAI = 'Marie DELAI';

interface Entry { label: string; libelle: string; date: string; status: string }

const key = (e: Entry) => `${e.label} | ${e.date} | ${e.status}`;

async function actionsEntries(page: Page): Promise<{ entries: Entry[]; pills: Record<string, number> }> {
  return page.evaluate(() => {
    const norm = (s: string | null | undefined) => (s ?? '').replace(/\s+/g, ' ').trim();
    const entries = Array.from(document.querySelectorAll('tbody tr'))
      .map(tr => Array.from(tr.querySelectorAll('td')) as HTMLElement[])
      .filter(tds => tds.length >= 6)
      .map(tds => ({
        label: norm(tds[1].innerText),
        libelle: norm(tds[2].innerText),
        date: /\d{2}\/\d{2}\/\d{4}/.exec(tds[4].innerText)?.[0] ?? '—',
        status: norm(tds[5].innerText),
      }));
    const pills: Record<string, number> = {};
    for (const b of Array.from(document.querySelectorAll('button'))) {
      const m = /^(.*?)\s*(\d+)$/.exec(norm(b.textContent));
      if (m) pills[m[1]] = Number(m[2]);
    }
    return { entries, pills };
  });
}

async function dashboardEntries(page: Page): Promise<{ entries: Entry[]; kpi: Record<string, string> }> {
  return page.evaluate(() => {
    const norm = (s: string | null | undefined) => (s ?? '').replace(/\s+/g, ' ').trim();
    const title = Array.from(document.querySelectorAll('div, h2, h3')).find(d => norm(d.textContent) === 'Échéances prioritaires');
    let card: Element | null = title ?? null;
    while (card && !card.querySelector('table')) card = card.parentElement;
    const entries = Array.from(card?.querySelectorAll('tbody tr') ?? [])
      .map(tr => Array.from(tr.querySelectorAll('td')) as HTMLElement[])
      .filter(tds => tds.length >= 4)
      .map(tds => ({
        label: norm(tds[0].querySelector('.font-semibold')?.textContent),
        libelle: norm(tds[0].querySelector('.text-xs')?.textContent),
        date: /\d{2}\/\d{2}\/\d{4}/.exec(tds[2].innerText)?.[0] ?? '—',
        status: norm(tds[3].innerText),
      }));
    const kpi: Record<string, string> = {};
    for (const lab of Array.from(document.querySelectorAll('div.uppercase'))) {
      const value = lab.parentElement?.nextElementSibling;
      if (value) kpi[norm(lab.textContent)] = norm(value.textContent);
    }
    return { entries, kpi };
  });
}

/** Statut du badge de chaque item d'habilitation sur la fiche travailleur ouverte (onglet Habilitation). */
async function ficheStatuses(page: Page): Promise<Record<string, string>> {
  await page.waitForFunction(() => document.body.innerText.includes('échéance le'));
  return page.evaluate(() =>
    Object.fromEntries(
      Array.from(document.querySelectorAll('[role="button"]'))
        .filter(r => r.querySelector('.font-medium'))
        .map(r => [r.querySelector('.font-medium')?.textContent?.trim() ?? '', r.querySelector('span.rounded-full')?.textContent?.trim() ?? '']),
    ),
  );
}

/** Inscrit le travailleur à une dosimétrie (lot E : date d'inscription, sans échéance ; pas de choix inscrit / non inscrit). */
async function inscrireDosimetrie(page: Page, item: string, iso: string) {
  await clickButton(page, item);
  await waitForModalOpen(page);
  await fillDate(page, "Date d'inscription", iso);
  await pressEnterIn(page, "Date d'inscription");
  await waitForModalClosed(page);
}

async function renseignerDate(page: Page, item: string, label: string, iso: string, extra?: () => Promise<void>) {
  await clickButton(page, item);
  await waitForModalOpen(page);
  await fillDate(page, label, iso);
  if (extra) await extra();
  await pressEnterIn(page, label);
  await waitForModalClosed(page);
}

describe('Cohérence Actions ↔ tableau de bord (E2E)', { timeout: 240_000 }, () => {
  let s: Session;
  let page: Page;
  let actions: Entry[] = [];
  let pills: Record<string, number> = {};

  beforeAll(async () => {
    s = await openSession();
    page = s.page;

    // ── Travailleur ──────────────────────────────────────────────────────────
    await goto(page, '/travailleurs');
    await clickButton(page, 'Ajouter un travailleur');
    await waitForModalOpen(page);
    await fill(page, 'Nom', 'COHERENCE');
    await fill(page, 'Prénom', 'Paul');
    await pressEnterIn(page, 'Prénom');
    await waitForModalClosed(page);
    await clickRow(page, 'COHERENCE');
    await waitForText(page, TRAVAILLEUR);
    await clickButton(page, 'Habilitation', { exact: true });
    await waitForText(page, "Items d'habilitation");
    await renseignerDate(page, 'Formation RP travailleurs', 'Date de réalisation', addMonthsIso(TODAY, -37));
    await renseignerDate(page, 'Formation RP patients', 'Date de réalisation', addMonthsIso(TODAY, -83));
    await inscrireDosimetrie(page, 'Dosimétrie passive', addMonthsIso(TODAY, -25));
    await renseignerDate(page, 'Visite médicale', 'Date de visite', addMonthsIso(TODAY, -10), async () => {
      await fill(page, 'Durée de validité (mois)', '12');
    });

    // ── Travailleur « délai par défaut » : formation RP travailleurs dans 2 mois ────
    await goto(page, '/travailleurs');
    await clickButton(page, 'Ajouter un travailleur');
    await waitForModalOpen(page);
    await fill(page, 'Nom', 'DELAI');
    await fill(page, 'Prénom', 'Marie');
    await pressEnterIn(page, 'Prénom');
    await waitForModalClosed(page);
    await clickRow(page, 'DELAI');
    await waitForText(page, TRAVAILLEUR_DELAI);
    await clickButton(page, 'Habilitation', { exact: true });
    await waitForText(page, "Items d'habilitation");
    await renseignerDate(page, 'Formation RP travailleurs', 'Date de réalisation', addMonthsIso(TODAY, -34));

    // ── Appareil ─────────────────────────────────────────────────────────────
    await clickNav(page, 'Appareils');
    await clickButton(page, 'Ajouter un appareil');
    await waitForModalOpen(page);
    await fill(page, 'Désignation', APPAREIL);
    await pressEnterIn(page, 'Désignation');
    await waitForModalClosed(page);
    await clickRow(page, APPAREIL);
    await page.waitForSelector('#onglet-controles');
    await page.click('#onglet-controles');
    await waitForText(page, 'Vérification technique interne');

    await clickButton(page, 'Saisie simple', { exact: true });
    await waitForModalOpen(page);
    await fillDate(page, 'Date de réalisation', addMonthsIso(TODAY, -13));
    await pressEnterIn(page, 'Date de réalisation');
    await waitForModalClosed(page);

    await clickButton(page, 'Saisir CQ externe');
    await waitForModalOpen(page);
    await fillDate(page, 'Date de réalisation', addMonthsIso(TODAY, -5));
    await pressEnterIn(page, 'Date de réalisation');
    await waitForModalClosed(page);
    await waitForText(page, 'Saisir la réalisation');
  }, 180_000);

  afterAll(async () => {
    await s?.close();
  });

  it('page Actions : 3 « En retard », 3 « À prévoir » (données de test)', async () => {
    await clickNav(page, 'Actions');
    await waitForText(page, 'Toutes les échéances réglementaires');
    await page.waitForFunction((t: string) => document.body.innerText.includes(t), {}, `${APPAREIL}`);
    await settle(page);
    ({ entries: actions, pills } = await actionsEntries(page));

    const retard = actions.filter(a => a.status === 'En retard');
    const aPrevoir = actions.filter(a => a.status === 'À prévoir');
    expect(retard.map(key).sort()).toEqual([
      `${APPAREIL} | ${isoToFr(addMonthsIso(TODAY, -1))} | En retard`, // vérification technique interne
      `${APPAREIL} | ${isoToFr(addMonthsIso(addMonthsIso(TODAY, -5), 3))} | En retard`, // 1er CQ interne
      `${TRAVAILLEUR} | ${isoToFr(addMonthsIso(TODAY, -1))} | En retard`, // formation RP travailleurs
    ].sort());
    expect(aPrevoir.map(key).sort()).toEqual([
      `${APPAREIL} | ${isoToFr(addMonthsIso(addMonthsIso(addMonthsIso(TODAY, -5), 3), 3))} | À prévoir`, // 2e CQ interne
      `${TRAVAILLEUR} | ${isoToFr(addMonthsIso(TODAY, 1))} | À prévoir`, // formation RP patients
      `${TRAVAILLEUR} | ${isoToFr(addMonthsIso(TODAY, 2))} | À prévoir`, // visite médicale
    ].sort());
    expect(pills['En retard']).toBe(3);
    expect(pills['À prévoir']).toBe(3);

    // Dosimétrie (lot E) : l'inscription ancienne n'est jamais signalée, la non-inscription l'est.
    const dosiPaul = actions.filter(a => a.label === TRAVAILLEUR && a.libelle.startsWith('Dosimétrie'));
    expect(dosiPaul.map(a => `${a.libelle} | ${a.date} | ${a.status}`)).toEqual(['Dosimétrie opérationnelle | — | Non inscrit']);
  });

  it('tableau de bord : mêmes statuts que la page Actions pour chaque échéance prioritaire', async () => {
    await clickNav(page, 'Dashboard');
    await waitForText(page, 'Échéances prioritaires');
    await page.waitForFunction((t: string) => document.body.innerText.includes(t), {}, APPAREIL);
    await settle(page);
    const { entries: dash } = await dashboardEntries(page);

    const mismatches: string[] = [];
    for (const d of dash) {
      const same = actions.filter(a => a.label === d.label && a.date === d.date);
      if (same.length === 0) mismatches.push(`absent de la page Actions : ${key(d)} (${d.libelle})`);
      else if (!same.some(a => a.status === d.status)) {
        mismatches.push(`statut différent pour ${d.label} ${d.date} (${d.libelle}) : tableau de bord « ${d.status} », Actions « ${same.map(a => a.status).join(' / ')} »`);
      }
    }
    expect(mismatches, mismatches.join('\n')).toEqual([]);

    // Moins de 8 éléments : le tableau de bord doit lister exactement les « En retard » + « À prévoir » d'Actions.
    const prioritaires = actions.filter(a => a.status === 'En retard' || a.status === 'À prévoir');
    expect(dash.map(key).sort()).toEqual(prioritaires.map(key).sort());
  });

  it('KPI « En retard » / « À prévoir » cohérents avec le nombre d\'éléments', async () => {
    const { entries: dash, kpi } = await dashboardEntries(page);
    const dashRetard = dash.filter(d => d.status === 'En retard').length;
    const dashAPrevoir = dash.filter(d => d.status === 'À prévoir').length;
    const detail = `KPI ${JSON.stringify(kpi)} — lignes tableau de bord : ${dashRetard} en retard, ${dashAPrevoir} à prévoir — Actions : ${pills['En retard']} en retard, ${pills['À prévoir']} à prévoir`;
    expect(Number(kpi['En retard']), detail).toBe(dashRetard);
    expect(Number(kpi['En retard']), detail).toBe(pills['En retard']);
    expect(Number(kpi['À prévoir']), detail).toBe(pills['À prévoir']);
  });

  it('fiche travailleur (onglet Habilitation) : mêmes statuts que la page Actions', async () => {
    await clickNav(page, 'Actions');
    await waitForText(page, TRAVAILLEUR);
    await clickRow(page, 'Formation radioprotection travailleurs');
    await waitForText(page, "Items d'habilitation");
    const byTitle: Record<string, string> = {
      'Formation RP travailleurs': 'Formation radioprotection travailleurs',
      'Formation RP patients': 'Formation radioprotection patients',
      'Visite médicale': 'Visite médicale',
    };
    const ficheStatus = await ficheStatuses(page);
    const mismatches: string[] = [];
    for (const [title, libelle] of Object.entries(byTitle)) {
      const a = actions.find(x => x.label === TRAVAILLEUR && x.libelle === libelle);
      if (a && a.status !== ficheStatus[title]) mismatches.push(`${title} : fiche « ${ficheStatus[title]} », Actions « ${a.status} »`);
    }
    expect(mismatches, mismatches.join('\n')).toEqual([]);
    expect(ficheStatus['Dosimétrie passive']).toBe('Inscrit');
    expect(ficheStatus['Dosimétrie opérationnelle']).toBe('Non inscrit');
  });

  it('formation dans 2 mois (délai par défaut) : même statut sur Actions, tableau de bord et fiche', async () => {
    const echeance = isoToFr(addMonthsIso(TODAY, 2));

    // Page Actions : seules les échéances en retard / à prévoir / non renseignées y figurent.
    const surActions = actions.filter(a => a.label === TRAVAILLEUR_DELAI && a.libelle === 'Formation radioprotection travailleurs');
    expect(surActions.length, JSON.stringify(surActions)).toBeLessThanOrEqual(1);
    const statutActions = surActions[0]?.status ?? 'À jour';

    await clickNav(page, 'Dashboard');
    await waitForText(page, 'Échéances prioritaires');
    await page.waitForFunction((t: string) => document.body.innerText.includes(t), {}, APPAREIL);
    await settle(page);
    const { entries: dash } = await dashboardEntries(page);
    const surDashboard = dash.filter(d => d.label === TRAVAILLEUR_DELAI && d.date === echeance);
    const statutDashboard = surDashboard[0]?.status ?? 'À jour';

    await goto(page, '/travailleurs');
    await clickRow(page, 'DELAI');
    await waitForText(page, TRAVAILLEUR_DELAI);
    await clickButton(page, 'Habilitation', { exact: true });
    await waitForText(page, "Items d'habilitation");
    await waitForText(page, `échéance le ${echeance}`);
    const statutFiche = (await ficheStatuses(page))['Formation RP travailleurs'];

    // Délai par défaut de la formation : 1 mois → échéance à 2 mois « À jour » (la fiche fait foi).
    expect({ fiche: statutFiche, actions: statutActions, dashboard: statutDashboard }).toEqual({
      fiche: 'À jour',
      actions: 'À jour',
      dashboard: 'À jour',
    });
  });

  it('page Actions : filtres statut × catégorie, adresse, retour arrière et largeur (lot U)', async () => {
    const recherche = (attendu: string) =>
      page.waitForFunction((q: string) => location.search === q, {}, attendu);
    const lignes = (n: number) =>
      page.waitForFunction((k: number) => document.querySelectorAll('tbody tr').length === k, {}, n);
    const pressed = (texte: string) =>
      page.evaluate((t: string) => {
        const norm = (x: string | null) => (x ?? '').replace(/\s+/g, ' ').trim();
        const b = Array.from(document.querySelectorAll('button[aria-pressed]')).find(x => norm(x.textContent).startsWith(t));
        return b?.getAttribute('aria-pressed') ?? null;
      }, texte);

    // L'adresse change avant le rendu (transition de React Router) : avant un nouveau clic,
    // attendre l'état du bouton (rendu), pas seulement l'adresse. Sinon le clic suivant part des
    // filtres de l'ancien rendu et en perd un (`?categorie=appareils` au lieu de
    // `?statut=en_retard&categorie=appareils`, échec intermittent de la CI du 17/12/2026).
    const etat = (texte: string, valeur: string) =>
      page.waitForFunction((t: string, v: string) => {
        const norm = (x: string | null) => (x ?? '').replace(/\s+/g, ' ').trim();
        const b = Array.from(document.querySelectorAll('button[aria-pressed]')).find(x => norm(x.textContent).startsWith(t));
        return b?.getAttribute('aria-pressed') === v;
      }, {}, texte, valeur);

    await goto(page, '/actions');
    await page.waitForFunction((t: string) => document.body.innerText.includes(t), {}, APPAREIL);
    await settle(page);

    // Statut ET catégorie : en retard parmi les appareils.
    await clickButton(page, 'En retard');
    await recherche('?statut=en_retard');
    await etat('En retard', 'true');
    await clickButton(page, 'Appareils');
    await recherche('?statut=en_retard&categorie=appareils');
    // L'adresse change avant le rendu (transition de React Router) : attendre le tableau filtré.
    await lignes(2);
    let r = await actionsEntries(page);
    expect(r.entries.map(e => `${e.label} | ${e.status}`)).toEqual([`${APPAREIL} | En retard`, `${APPAREIL} | En retard`]);
    // Compteurs : ceux du statut suivent la catégorie, ceux de la catégorie suivent le statut.
    expect(r.pills['En retard']).toBe(2);
    expect(r.pills['Travailleurs']).toBe(1);
    expect(r.pills['Toutes']).toBe(3);
    expect(await pressed('Appareils')).toBe('true');

    // Retour arrière / avant : les filtres suivent l'adresse.
    await page.goBack();
    await recherche('?statut=en_retard');
    await lignes(3);
    expect(await pressed('Toutes')).toBe('true');
    await page.goForward();
    await recherche('?statut=en_retard&categorie=appareils');
    await lignes(2);

    // Second clic sur un filtre actif : il se désactive ; « Tout » / « Toutes » actifs : sans effet.
    await clickButton(page, 'Appareils');
    await recherche('?statut=en_retard');
    await etat('Appareils', 'false');
    await etat('Toutes', 'true');
    await clickButton(page, 'En retard');
    await recherche('');
    await etat('En retard', 'false');
    await clickButton(page, 'Toutes');
    await recherche('');
    await etat('Toutes', 'true');

    // Ancienne valeur « a_venir » (filtre « À venir » renommé « À prévoir ») et rechargement.
    await goto(page, '/actions?statut=a_venir&categorie=travailleurs');
    await page.waitForFunction((t: string) => document.body.innerText.includes(t), {}, TRAVAILLEUR);
    await settle(page);
    await lignes(2);
    r = await actionsEntries(page);
    expect(r.entries.map(e => `${e.label} | ${e.status}`).sort()).toEqual([`${TRAVAILLEUR} | À prévoir`, `${TRAVAILLEUR} | À prévoir`]);
    expect(await pressed('À prévoir')).toBe('true');

    // Aucune correspondance : état vide avec réinitialisation.
    await goto(page, '/actions?statut=en_retard&categorie=etablissement');
    await waitForText(page, 'Aucune action ne correspond aux filtres choisis.');
    await clickButton(page, 'Réinitialiser les filtres');
    await recherche('');
    await page.waitForFunction((t: string) => document.body.innerText.includes(t), {}, APPAREIL);

    // Retour à la ligne : aucun défilement horizontal de <main> à 1024 px ni à 1440 px.
    for (const width of [1024, 1440]) {
      await page.setViewport({ width, height: 900 });
      await settle(page);
      const debord = await page.evaluate(() => {
        const main = document.querySelector('main')!;
        return main.scrollWidth - main.clientWidth;
      });
      expect(debord, `largeur ${width}`).toBeLessThanOrEqual(0);
    }
    await page.setViewport({ width: 1440, height: 1000 });
  });
});
