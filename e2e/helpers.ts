/**
 * Helpers partagés des tests E2E (Puppeteer).
 *
 * Prérequis : `npm run dev` sur http://localhost:1420 (frontend seul, backend mocké en
 * mémoire et persistant en sessionStorage, authentification bypassée).
 *
 * Principes :
 *  - chaque fichier de test ouvre son propre navigateur + contexte isolé (sessionStorage vierge) ;
 *  - les champs sont retrouvés par leur libellé (`<label for>` → `id`), comme un utilisateur ;
 *  - la saisie se fait au clavier (page.type / Entrée / Échap), pas via des setters natifs ;
 *  - on attend des textes / états du DOM plutôt que des pauses arbitraires.
 */
import puppeteer, { type Browser, type BrowserContext, type ElementHandle, type Page } from 'puppeteer';

export const BASE_URL = process.env.E2E_BASE_URL ?? 'http://localhost:1420';
export const NAV_TIMEOUT = 20_000;
export const WAIT_TIMEOUT = 10_000;

// ── Dates (calculées relativement à aujourd'hui, heure locale) ────────────────

const pad = (n: number) => String(n).padStart(2, '0');

export function todayIso(): string {
  const n = new Date();
  return `${n.getFullYear()}-${pad(n.getMonth() + 1)}-${pad(n.getDate())}`;
}

/** Même arithmétique que src/lib/dates.ts#addMonthsIso (jour borné au dernier jour du mois). */
export function addMonthsIso(iso: string, months: number): string {
  const [y, m, d] = iso.split('-').map(Number);
  const target = new Date(Date.UTC(y, m - 1 + months, 1));
  const lastDay = new Date(Date.UTC(target.getUTCFullYear(), target.getUTCMonth() + 1, 0)).getUTCDate();
  target.setUTCDate(Math.min(d, lastDay));
  return `${target.getUTCFullYear()}-${pad(target.getUTCMonth() + 1)}-${pad(target.getUTCDate())}`;
}

export function addDaysIso(iso: string, days: number): string {
  const [y, m, d] = iso.split('-').map(Number);
  const t = new Date(Date.UTC(y, m - 1, d + days));
  return `${t.getUTCFullYear()}-${pad(t.getUTCMonth() + 1)}-${pad(t.getUTCDate())}`;
}

/** AAAA-MM-JJ → JJ/MM/AAAA */
export function isoToFr(iso: string): string {
  const [y, m, d] = iso.split('-');
  return `${d}/${m}/${y}`;
}

/** AAAA-MM-JJ → chiffres tapés au clavier (JJMMAAAA) : le composant DateInput insère les « / ». */
export function isoToKeys(iso: string): string {
  return isoToFr(iso).replace(/\//g, '');
}

export type Status = 'En retard' | 'À prévoir' | 'À jour' | 'Non renseigné';

/** Miroir de src/lib/status.ts#statusFromDate (libellés de l'UI). */
export function expectedStatus(deadlineIso: string | null, alertMonths: number): Status {
  if (!deadlineIso) return 'Non renseigné';
  const today = todayIso();
  if (deadlineIso <= today) return 'En retard';
  if (deadlineIso <= addMonthsIso(today, alertMonths)) return 'À prévoir';
  return 'À jour';
}

/** NIR valide (clé = 97 - corps mod 97) à partir d'un corps de 13 chiffres. */
export function nssKey(body13: string): string {
  return pad(97 - Number(BigInt(body13) % 97n));
}

// ── Navigateur isolé ──────────────────────────────────────────────────────────

/**
 * Neutralise le WebSocket HMR de Vite : d'autres sessions modifient src/** pendant les tests,
 * et chaque modification provoque sinon un rechargement complet de la page en plein scénario
 * (modale perdue, clic sur un document détruit). Le code chargé reste celui du `goto`.
 */
function disableViteHmr() {
  const Native = window.WebSocket;
  class Inert extends EventTarget {
    readyState = 0;
    url: string;
    protocol = 'vite-hmr';
    constructor(url: string) {
      super();
      this.url = url;
    }
    send() { /* jamais ouvert */ }
    close() { /* rien */ }
  }
  const Patched = function (this: unknown, url: string | URL, protocols?: string | string[]) {
    const list = Array.isArray(protocols) ? protocols : protocols ? [protocols] : [];
    if (list.includes('vite-hmr')) return new Inert(String(url)) as unknown as WebSocket;
    return new Native(url, protocols);
  } as unknown as typeof WebSocket;
  Object.assign(Patched, { CONNECTING: 0, OPEN: 1, CLOSING: 2, CLOSED: 3, prototype: Native.prototype });
  window.WebSocket = Patched;
}

/** Fonctions injectées dans chaque document (window.__e2e) pour retrouver les champs. */
function installPageHelpers() {
  const norm = (s: string | null | undefined) => (s ?? '').replace(/\*/g, '').replace(/\s+/g, ' ').trim();
  /** Modale ouverte la plus haute (overlay .fixed.inset-0), sinon le document. */
  const scope = (): ParentNode => {
    const overlays = Array.from(document.querySelectorAll('.fixed.inset-0'));
    return (overlays[overlays.length - 1] as HTMLElement | undefined) ?? document;
  };
  const visible = (el: Element) => (el as HTMLElement).offsetParent !== null || (el as HTMLElement).getClientRects().length > 0;
  const field = (label: string): HTMLElement | null => {
    const labels = Array.from(scope().querySelectorAll('label[for]')) as HTMLLabelElement[];
    const lab = labels.find(l => norm(l.textContent) === label) ?? labels.find(l => norm(l.textContent).startsWith(label));
    return lab ? document.getElementById(lab.htmlFor) : null;
  };
  const fieldError = (label: string): string => {
    const el = field(label);
    if (!el) return '';
    const ids = (el.getAttribute('aria-describedby') ?? '').split(/\s+/).filter(Boolean);
    for (const id of ids) {
      const d = document.getElementById(id);
      if (d && d.getAttribute('role') === 'alert') return norm(d.textContent);
    }
    return '';
  };
  const fieldHint = (label: string): string => {
    const el = field(label);
    if (!el) return '';
    const ids = (el.getAttribute('aria-describedby') ?? '').split(/\s+/).filter(Boolean);
    return ids.map(id => norm(document.getElementById(id)?.textContent)).join(' ');
  };
  const button = (text: string, exact: boolean): HTMLButtonElement | null => {
    const btns = Array.from(scope().querySelectorAll('button, [role="button"]')).filter(visible) as HTMLButtonElement[];
    return btns.find(b => (exact ? norm(b.textContent) === text : norm(b.textContent).includes(text))) ?? null;
  };
  /** Valeur d'un ReadField (libellé dans un div.text-xs, valeur dans le div suivant). */
  const readField = (label: string): string | null => {
    const lab = Array.from(document.querySelectorAll('div')).find(
      d => norm(d.textContent) === label && d.nextElementSibling && d.parentElement?.children.length === 2,
    );
    return lab ? norm(lab.nextElementSibling!.textContent) : null;
  };
  /**
   * Badge (span.rounded-full) à côté du bouton « Supprimer » de l'en-tête de page (hors modale).
   * Lot O2 : les fiches n'ont plus de « Modifier » global (édition section par section).
   */
  const headerBadge = (): string => {
    const btn = Array.from(document.querySelectorAll('button')).find(
      b => norm(b.textContent) === 'Supprimer' && !b.closest('.fixed.inset-0'),
    );
    const badge = btn?.parentElement?.querySelector(':scope > span.rounded-full');
    return norm(badge?.textContent);
  };
  const modalOpen = () => document.querySelectorAll('.fixed.inset-0').length > 0;
  (window as unknown as { __e2e: unknown }).__e2e = { norm, scope, field, fieldError, fieldHint, button, readField, headerBadge, modalOpen };
}

export interface E2EWindow {
  __e2e: {
    norm: (s: string | null | undefined) => string;
    scope: () => ParentNode;
    field: (label: string) => HTMLElement | null;
    fieldError: (label: string) => string;
    fieldHint: (label: string) => string;
    button: (text: string, exact: boolean) => HTMLButtonElement | null;
    readField: (label: string) => string | null;
    headerBadge: () => string;
    modalOpen: () => boolean;
  };
}
// Raccourci typé pour le code évalué dans la page.
type W = Window & E2EWindow;

export interface Session {
  browser: Browser;
  context: BrowserContext;
  page: Page;
  close: () => Promise<void>;
}

/** Page de la session E2E en cours : utilisée par e2e/setup.ts pour la capture d'écran en cas d'échec. */
export let currentPage: Page | null = null;

/** Nouveau navigateur + contexte incognito : sessionStorage (store du mock) vierge. */
export async function openSession(): Promise<Session> {
  const browser = await puppeteer.launch({
    headless: true,
    args: ['--no-sandbox', '--disable-setuid-sandbox', '--lang=fr-FR'],
  });
  const context = await browser.createBrowserContext();
  const page = await context.newPage();
  await page.setViewport({ width: 1440, height: 1000 });
  page.setDefaultTimeout(WAIT_TIMEOUT);
  await page.evaluateOnNewDocument(disableViteHmr);
  await page.evaluateOnNewDocument(installPageHelpers);
  // Premier chargement : Vite peut pré-bundler les dépendances (serveur « froid »).
  await page.goto(BASE_URL, { waitUntil: 'load', timeout: 60_000 });
  await page.waitForSelector('aside nav', { timeout: 60_000 });
  // Garantit un store vierge même si le contexte était réutilisé.
  await page.evaluate(() => sessionStorage.clear());
  await goto(page, '/');
  currentPage = page;
  return {
    browser,
    context,
    page,
    close: async () => {
      if (currentPage === page) currentPage = null;
      await browser.close();
    },
  };
}

/** Chargement complet d'une route (le store du mock survit via sessionStorage). */
export async function goto(page: Page, path: string): Promise<void> {
  await page.goto(`${BASE_URL}${path}`, { waitUntil: 'load', timeout: NAV_TIMEOUT });
  await page.waitForSelector('aside nav', { timeout: NAV_TIMEOUT });
  // L'écran de démarrage (#splash, index.html) recouvre l'application ~1,5 s et intercepte les clics.
  await page.waitForFunction(() => !document.getElementById('splash'), { timeout: NAV_TIMEOUT });
  // Modules chargés à la demande (le mock répond en mémoire, sans requête réseau).
  await settle(page, 200);
}

/**
 * Laisse l'UI se stabiliser (modules chargés à la demande, rendus différés). Borné : en CI le réseau
 * peut ne jamais être totalement inactif (requêtes longues de Vite), ce qui n'est pas une erreur.
 */
export async function settle(page: Page, idleTime = 300): Promise<void> {
  await page.waitForNetworkIdle({ idleTime, timeout: 3_000 }).catch(() => undefined);
}

/** Navigation interne (comme un clic dans la barre latérale), sans recharger l'application. */
export async function clickNav(page: Page, label: string): Promise<void> {
  const link = await page.waitForFunction(
    (l: string) => {
      const w = window as unknown as W;
      return Array.from(document.querySelectorAll('aside a')).find(a => w.__e2e.norm(a.textContent).startsWith(l)) ?? null;
    },
    {},
    label,
  );
  const el = link.asElement() as ElementHandle<Element>;
  await el.click();
  // React Router 7 navigue dans une transition : l'ancienne page reste affichée jusqu'au rendu de la
  // nouvelle. On attend que le lien devienne actif (aria-current posé par NavLink au commit).
  await page.waitForFunction((a: Element) => a.getAttribute('aria-current') === 'page', {}, el);
}

// ── Attentes ─────────────────────────────────────────────────────────────────

export async function waitForText(page: Page, text: string, timeout = WAIT_TIMEOUT): Promise<void> {
  await page.waitForFunction((t: string) => document.body.innerText.includes(t), { timeout }, text);
}

/**
 * Attend que les notifications (toasts) affichées disparaissent. Le pointeur de la souris reste là
 * où le dernier clic l'a laissé : s'il survole la zone des notifications (en bas à droite), elles
 * restent affichées (minuteur suspendu) et recouvrent les boutons voisins. On l'écarte d'abord.
 */
export async function waitForNoToast(page: Page, timeout = WAIT_TIMEOUT * 2): Promise<void> {
  await page.mouse.move(0, 0);
  await page.waitForFunction(() => !document.querySelector('[data-sonner-toast]'), { timeout });
}

export async function waitForNoText(page: Page, text: string, timeout = WAIT_TIMEOUT): Promise<void> {
  await page.waitForFunction((t: string) => !document.body.innerText.includes(t), { timeout }, text);
}

export async function waitForModalOpen(page: Page): Promise<void> {
  await page.waitForFunction(() => (window as unknown as W).__e2e.modalOpen());
}

export async function waitForModalClosed(page: Page): Promise<void> {
  await page.waitForFunction(() => !(window as unknown as W).__e2e.modalOpen());
}

// ── Champs de formulaire ─────────────────────────────────────────────────────

/** Contrôle associé au libellé `label` (dans la modale ouverte, sinon la page). */
export async function field(page: Page, label: string): Promise<ElementHandle<HTMLElement>> {
  const h = await page.waitForFunction((l: string) => (window as unknown as W).__e2e.field(l), {}, label);
  return h.asElement() as ElementHandle<HTMLElement>;
}

/** Vide le champ (Ctrl+A, Retour arrière) puis tape `text` caractère par caractère. */
export async function fill(page: Page, label: string, text: string): Promise<ElementHandle<HTMLElement>> {
  const el = await field(page, label);
  await el.focus();
  await page.keyboard.down('Control');
  await page.keyboard.press('KeyA');
  await page.keyboard.up('Control');
  await page.keyboard.press('Backspace');
  if (text) await page.keyboard.type(text);
  return el;
}

/** Saisie puis sortie du champ (Tab) pour déclencher la validation « au blur ». */
export async function fillAndBlur(page: Page, label: string, text: string): Promise<void> {
  await fill(page, label, text);
  await page.keyboard.press('Tab');
}

/** Choisit une option d'un <select> retrouvé par son libellé. */
export async function selectOption(page: Page, label: string, value: string): Promise<void> {
  const el = await field(page, label);
  await (el as unknown as ElementHandle<HTMLSelectElement>).select(value);
}

/** Valeur courante d'un champ. */
export async function fieldValue(page: Page, label: string): Promise<string> {
  const el = await field(page, label);
  return el.evaluate(e => (e as HTMLInputElement).value);
}

/**
 * Ouvre une section éditable en place (bouton « Modifier » de son en-tête, lot O) et attend que
 * le focus soit sur son premier champ : il y est placé après le rendu, une saisie commencée avant
 * finirait en partie dans ce premier champ sur un runner CI lent.
 */
export async function ouvrirSection(page: Page, section: string, premierChamp: string, timeout = WAIT_TIMEOUT): Promise<void> {
  await (await page.waitForSelector(`#modifier-${section}:not([disabled])`, { timeout }))!.click();
  await page.waitForFunction((id: string) => document.activeElement?.id === id, { timeout }, premierChamp);
}

/**
 * Attend qu'un champ ait la valeur attendue (préremplissage, mise en forme au blur…).
 * Lire la valeur une seule fois juste après l'ouverture d'une modale est fragile :
 * le champ se synchronise un rendu plus tard, ce qui échoue sur un runner CI lent.
 */
export async function waitForFieldValue(page: Page, label: string, expected: string, timeout = WAIT_TIMEOUT): Promise<void> {
  const deadline = Date.now() + timeout;
  let last = '';
  while (Date.now() < deadline) {
    last = await fieldValue(page, label).catch(() => '');
    if (last === expected) return;
    await new Promise(r => setTimeout(r, 50));
  }
  throw new Error(`Champ « ${label} » : attendu « ${expected} », obtenu « ${last} » après ${timeout} ms`);
}

/**
 * Saisit une date (JJ/MM/AAAA) et s'assure qu'elle reste affichée. À l'ouverture d'une modale, le
 * DateInput se resynchronise sur sa valeur initiale dans un effet différé : sur une machine chargée,
 * ce reset peut survenir après la frappe et effacer la saisie (la modale enregistre alors une date
 * vide). On vérifie donc que la valeur tient 300 ms, et on ressaisit sinon.
 */
export async function fillDate(page: Page, label: string, iso: string): Promise<void> {
  const expected = isoToFr(iso);
  for (let attempt = 0; attempt < 5; attempt++) {
    await fill(page, label, isoToKeys(iso));
    const start = Date.now();
    let ok = true;
    while (Date.now() - start < 300) {
      if ((await fieldValue(page, label).catch(() => '')) !== expected) { ok = false; break; }
      await new Promise(r => setTimeout(r, 50));
    }
    if (ok) return;
  }
  await waitForFieldValue(page, label, expected);
}

/** Entrée dans le champ : soumet le formulaire. */
export async function pressEnterIn(page: Page, label: string): Promise<void> {
  const el = await field(page, label);
  await el.focus();
  await page.keyboard.press('Enter');
}

export async function pressEscape(page: Page): Promise<void> {
  await page.keyboard.press('Escape');
}

/** Attend le message d'erreur (role="alert") sous le champ et le renvoie. */
export async function waitForFieldError(page: Page, label: string, contains: string): Promise<string> {
  try {
    await page.waitForFunction(
      (l: string, c: string) => (window as unknown as W).__e2e.fieldError(l).includes(c),
      {},
      label,
      contains,
    );
  } catch (e) {
    const actual = await fieldError(page, label);
    throw new Error(`Erreur attendue sous « ${label} » contenant « ${contains} » — obtenu : « ${actual} »`, { cause: e });
  }
  return fieldError(page, label);
}

export async function fieldError(page: Page, label: string): Promise<string> {
  return page.evaluate((l: string) => (window as unknown as W).__e2e.fieldError(l), label);
}

export async function waitForNoFieldError(page: Page, label: string): Promise<void> {
  await page.waitForFunction((l: string) => (window as unknown as W).__e2e.fieldError(l) === '', {}, label);
}

export async function fieldHint(page: Page, label: string): Promise<string> {
  return page.evaluate((l: string) => (window as unknown as W).__e2e.fieldHint(l), label);
}

export async function waitForFieldHint(page: Page, label: string, contains: string): Promise<string> {
  try {
    await page.waitForFunction(
      (l: string, c: string) => (window as unknown as W).__e2e.fieldHint(l).includes(c),
      {},
      label,
      contains,
    );
  } catch (e) {
    const actual = await fieldHint(page, label);
    throw new Error(`Aide attendue sous « ${label} » contenant « ${contains} » — obtenu : « ${actual} »`, { cause: e });
  }
  return fieldHint(page, label);
}

// ── Boutons ──────────────────────────────────────────────────────────────────

/** Clique (vrai clic souris) le bouton visible dont le texte contient / vaut `text`, dans la modale ouverte sinon la page. */
export async function clickButton(page: Page, text: string, opts: { exact?: boolean } = {}): Promise<void> {
  let h;
  try {
    h = await page.waitForFunction(
      (t: string, exact: boolean) => (window as unknown as W).__e2e.button(t, exact),
      {},
      text,
      Boolean(opts.exact),
    );
  } catch (e) {
    throw new Error(`Bouton introuvable : « ${text} »`, { cause: e });
  }
  await (h.asElement() as ElementHandle<Element>).click();
}

// ── Lecture ──────────────────────────────────────────────────────────────────

/** Valeur affichée d'un champ en lecture seule (ReadField). */
export async function readField(page: Page, label: string): Promise<string | null> {
  return page.evaluate((l: string) => (window as unknown as W).__e2e.readField(l), label);
}

export async function waitForReadField(page: Page, label: string, expected: string): Promise<void> {
  try {
    await page.waitForFunction(
      (l: string, v: string) => (window as unknown as W).__e2e.readField(l) === v,
      {},
      label,
      expected,
    );
  } catch (e) {
    const actual = await readField(page, label);
    throw new Error(`« ${label} » attendu « ${expected} » — obtenu « ${actual} »`, { cause: e });
  }
}

export async function headerBadge(page: Page): Promise<string> {
  return page.evaluate(() => (window as unknown as W).__e2e.headerBadge());
}

export async function waitForHeaderBadge(page: Page, expected: string, timeout = WAIT_TIMEOUT * 2): Promise<void> {
  try {
    await page.waitForFunction(
      (v: string) => (window as unknown as W).__e2e.headerBadge() === v,
      { timeout },
      expected,
    );
  } catch (e) {
    throw new Error(`Badge d'en-tête attendu « ${expected} » — obtenu « ${await headerBadge(page)} »`, { cause: e });
  }
}

/** Texte du fil d'Ariane (dernier segment, dans l'en-tête). */
export async function breadcrumbCurrent(page: Page): Promise<string> {
  return page.evaluate(() => {
    const w = window as unknown as W;
    const spans = document.querySelectorAll('header > div:first-child > span');
    return w.__e2e.norm(spans[spans.length - 1]?.textContent);
  });
}

/** Clique la ligne de tableau contenant `text`. */
export async function clickRow(page: Page, text: string): Promise<void> {
  const h = await page.waitForFunction(
    (t: string) => Array.from(document.querySelectorAll('tbody tr')).find(r => r.textContent?.includes(t)) ?? null,
    {},
    text,
  );
  await (h.asElement() as ElementHandle<Element>).click();
}

/** Cellules texte des lignes du premier tableau dont la carte contient `cardTitle` (ou de tous les tableaux). */
export async function tableRows(page: Page, cardTitle?: string): Promise<string[][]> {
  return page.evaluate((title: string | null) => {
    const w = window as unknown as W;
    let tables = Array.from(document.querySelectorAll('table'));
    if (title) {
      tables = tables.filter(t => {
        let p: Element | null = t.parentElement;
        while (p && p !== document.body) {
          if (Array.from(p.querySelectorAll('h2, h3, div')).some(h => w.__e2e.norm(h.textContent) === title)) return true;
          p = p.parentElement;
        }
        return false;
      });
    }
    const table = tables[0];
    if (!table) return [];
    return Array.from(table.querySelectorAll('tbody tr')).map(tr =>
      Array.from(tr.querySelectorAll('td')).map(td => w.__e2e.norm((td as HTMLElement).innerText)),
    );
  }, cardTitle ?? null);
}
