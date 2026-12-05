/**
 * E2E : cohérence page Actions ↔ tableau de bord (« Échéances prioritaires » + KPI).
 *
 * Données saisies par l'UI, relatives à aujourd'hui (seuil d'alerte Actions/Dashboard : 3 mois) :
 *  - travailleur PAUL Cohérence : formation RP travailleurs échue (−1 mois), formation RP patients
 *    dans 1 mois, visite médicale dans 2 mois (visite il y a 10 mois, validité 12 mois),
 *    inscrit à la dosimétrie passive il y a 25 mois (sans échéance : jamais en retard, lot E),
 *    non inscrit à la dosimétrie opérationnelle (signalé « Non inscrit ») ;
 *  - appareil « Scanner Cohérence » : vérification annuelle échue (−1 mois),
 *    CQ externe il y a 4 mois → internes à −1 mois (en retard), +2 mois (à prévoir), +5 mois (à jour).
 *  - travailleur Marie DELAI : formation RP travailleurs dans 2 mois, délai d'alerte par défaut (1 mois).
 * Attendu : 3 « En retard », 3 « À prévoir », mêmes statuts sur les deux pages pour une même échéance,
 * KPI « En retard » = nombre d'éléments en retard ; statuts identiques sur la fiche travailleur.
 * Délai d'alerte des habilitations : par item (travailleur > établissement > défaut), comme sur la fiche ;
 * la formation de Marie DELAI est donc « À jour » partout (et non « À prévoir » via un seuil fixe de 3 mois).
 */
import { describe, it, expect, beforeAll, afterAll } from 'vitest';
import type { ElementHandle, Page } from 'puppeteer';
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

/** Inscrit le travailleur à une dosimétrie (lot E : date d'inscription, sans échéance). */
async function inscrireDosimetrie(page: Page, item: string, iso: string) {
  await clickButton(page, item);
  await waitForModalOpen(page);
  const radio = await page.waitForFunction(() =>
    Array.from(document.querySelectorAll('[role="dialog"] label')).find(l => l.textContent?.trim() === 'Inscrit') ?? null,
  );
  await (radio.asElement() as ElementHandle<Element>).click();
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
    await waitForText(page, 'Vérification annuelle interne');

    await clickButton(page, 'Saisir', { exact: true });
    await waitForModalOpen(page);
    await fillDate(page, 'Date de réalisation', addMonthsIso(TODAY, -13));
    await pressEnterIn(page, 'Date de réalisation');
    await waitForModalClosed(page);

    await clickButton(page, 'Saisir CQ externe');
    await waitForModalOpen(page);
    await fillDate(page, 'Date de réalisation', addMonthsIso(TODAY, -4));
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
      `${APPAREIL} | ${isoToFr(addMonthsIso(TODAY, -1))} | En retard`, // vérification annuelle
      `${APPAREIL} | ${isoToFr(addMonthsIso(addMonthsIso(TODAY, -4), 3))} | En retard`, // CQ partiel 3 mois
      `${TRAVAILLEUR} | ${isoToFr(addMonthsIso(TODAY, -1))} | En retard`, // formation RP travailleurs
    ].sort());
    expect(aPrevoir.map(key).sort()).toEqual([
      `${APPAREIL} | ${isoToFr(addMonthsIso(addMonthsIso(TODAY, -4), 6))} | À prévoir`, // CQ complet 6 mois
      `${TRAVAILLEUR} | ${isoToFr(addMonthsIso(TODAY, 1))} | À prévoir`, // formation RP patients
      `${TRAVAILLEUR} | ${isoToFr(addMonthsIso(TODAY, 2))} | À prévoir`, // visite médicale
    ].sort());
    expect(pills['En retard']).toBe(3);
    expect(pills['À venir']).toBe(3);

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
    const detail = `KPI ${JSON.stringify(kpi)} — lignes tableau de bord : ${dashRetard} en retard, ${dashAPrevoir} à prévoir — Actions : ${pills['En retard']} en retard, ${pills['À venir']} à venir`;
    expect(Number(kpi['En retard']), detail).toBe(dashRetard);
    expect(Number(kpi['En retard']), detail).toBe(pills['En retard']);
    expect(Number(kpi['À prévoir']), detail).toBe(pills['À venir']);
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
});
