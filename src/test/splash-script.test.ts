// Tests de l'écran de démarrage de index.html (public/splash.js), exécuté dans jsdom avec le
// balisage réel de index.html.
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

const ROOT = resolve(__dirname, '../..');
const SCRIPT = readFileSync(resolve(ROOT, 'public/splash.js'), 'utf-8');
const INDEX = readFileSync(resolve(ROOT, 'index.html'), 'utf-8');
const SPLASH_HTML = INDEX.slice(INDEX.indexOf('<div id="splash">'), INDEX.indexOf('<div id="root">'));

// Écouteurs ajoutés par le script : retirés après chaque test pour ne pas s'accumuler.
let listeners: Array<[string, EventListenerOrEventListenerObject, boolean | AddEventListenerOptions | undefined]> = [];

function load() {
  document.body.innerHTML = SPLASH_HTML;
  const add = window.addEventListener.bind(window);
  const spy = vi.spyOn(window, 'addEventListener').mockImplementation((type, fn, opts) => {
    listeners.push([type, fn, opts]);
    add(type, fn, opts);
  });
  new Function(SCRIPT)();
  spy.mockRestore();
}

const $ = (sel: string) => document.querySelector(sel) as HTMLElement;
const states = () => [...document.querySelectorAll('.splash-step')].map(li => li.getAttribute('data-state'));
const splashApi = () => window.PCRSplash!;

describe('écran de démarrage (public/splash.js)', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    load();
  });

  afterEach(() => {
    for (const [type, fn, opts] of listeners) window.removeEventListener(type, fn, opts);
    listeners = [];
    delete window.PCRSplash;
    document.body.innerHTML = '';
    vi.useRealTimers();
  });

  it("le script n'est pas inline (CSP Tauri script-src 'self') et précède le bundle", () => {
    expect(INDEX).toContain('<script src="/splash.js"></script>');
    expect(INDEX.indexOf('/splash.js')).toBeLessThan(INDEX.indexOf('/src/main.tsx'));
    expect(INDEX).not.toMatch(/<script>(?!<\/script>)/);
  });

  it("affiche les quatre étapes, la fenêtre faite et l'interface en cours", () => {
    expect(document.querySelectorAll('.splash-step')).toHaveLength(4);
    expect(states()).toEqual(['done', 'active', 'pending', 'pending']);
    expect($('[data-splash-status]').textContent).toBe("Étape 2 sur 4 : Chargement de l'interface");
  });

  it('fait avancer le compteur de temps écoulé et la durée de l’étape en cours', () => {
    expect($('[data-splash-elapsed]').textContent).toBe('Temps écoulé : 0 s');
    vi.advanceTimersByTime(4000);
    expect($('[data-splash-elapsed]').textContent).toBe('Temps écoulé : 4 s');
    expect(document.querySelectorAll('.splash-step-time')[1].textContent).toBe('4 s');
  });

  it('avance d’étape en étape avec la barre de progression, sans jamais reculer', () => {
    const bar = $('[data-splash-bar]');
    expect(bar.style.width).toBe('37.5%');
    splashApi().step('db');
    expect(states()).toEqual(['done', 'done', 'active', 'pending']);
    expect(bar.style.width).toBe('62.5%');
    splashApi().step('script'); // retour en arrière ignoré
    splashApi().step('inconnue'); // étape inconnue ignorée
    expect(states()).toEqual(['done', 'done', 'active', 'pending']);
    splashApi().step('session');
    expect(states()).toEqual(['done', 'done', 'done', 'active']);
  });

  it('conserve la durée des étapes terminées qui ont pris au moins une seconde', () => {
    vi.advanceTimersByTime(2500);
    splashApi().step('db');
    const times = document.querySelectorAll('.splash-step-time');
    expect(times[1].textContent).toBe('2 s');
    expect(times[0].textContent).toBe('');
  });

  it("prévient qu'une étape est lente, avec l'aide du trousseau pour la base", () => {
    splashApi().step('db');
    const slow = $('[data-splash-slow]');
    expect(slow.hidden).toBe(true);
    vi.advanceTimersByTime(9500);
    expect(slow.hidden).toBe(true);
    vi.advanceTimersByTime(500);
    expect(slow.hidden).toBe(false);
    expect(slow.textContent).toMatch(/Tant que le compteur avance/);
    expect(slow.textContent).toMatch(/Toujours autoriser/);
    splashApi().step('session');
    expect(slow.hidden).toBe(true);
  });

  it("n'ajoute pas l'aide du trousseau pour une autre étape lente", () => {
    vi.advanceTimersByTime(10000);
    expect($('[data-splash-slow]').hidden).toBe(false);
    expect($('[data-splash-slow]').textContent).not.toMatch(/trousseau/);
  });

  it("retire l'écran à la fin et arrête le compteur", () => {
    splashApi().finish();
    expect($('#splash').classList.contains('fading')).toBe(true);
    vi.advanceTimersByTime(300);
    expect(document.getElementById('splash')).toBeNull();
    expect(vi.getTimerCount()).toBe(0);
  });

  it('affiche une erreur JavaScript, marque l’étape en erreur et propose de recharger', () => {
    window.dispatchEvent(new ErrorEvent('error', { message: "SyntaxError: export 'NavLink' introuvable" }));
    expect($('[data-splash-error]').hidden).toBe(false);
    expect($('[data-splash-error-text]').textContent).toBe("SyntaxError: export 'NavLink' introuvable");
    expect(states()).toEqual(['done', 'error', 'pending', 'pending']);
    expect($('[data-splash-subtitle]').textContent).toBe('Démarrage interrompu');
    expect(vi.getTimerCount()).toBe(0); // compteur figé : on n'attend plus
    expect(document.querySelector('[data-splash-reload]')).not.toBeNull();
    splashApi().finish(); // ne masque pas l'erreur
    expect(document.getElementById('splash')).not.toBeNull();
  });

  it("signale un fichier de l'application qui ne se charge pas", () => {
    const script = document.createElement('script');
    script.src = `${window.location.origin}/assets/index-abc123.js?v=1`;
    document.body.appendChild(script);
    script.dispatchEvent(new Event('error'));
    expect($('[data-splash-error-text]').textContent).toBe(
      "Impossible de charger un fichier de l'application (index-abc123.js).",
    );
  });

  describe("diagnostic d'un script de l'application qui ne se charge pas", () => {
    const url = () => `${window.location.origin}/assets/index-abc123.js`;
    const text = () => $('[data-splash-error-text]').textContent ?? '';

    function failScript(type = 'module') {
      const script = document.createElement('script');
      script.type = type;
      script.src = url();
      document.body.appendChild(script);
      script.dispatchEvent(new Event('error'));
    }

    function mockFetch(impl: () => Promise<unknown>) {
      const fetchMock = vi.fn(impl);
      vi.stubGlobal('fetch', fetchMock);
      return fetchMock;
    }

    afterEach(() => {
      vi.unstubAllGlobals();
    });

    it('affiche le statut HTTP quand le fichier est introuvable, sans nouvel essai', async () => {
      const fetchMock = mockFetch(() =>
        Promise.resolve({ ok: false, status: 404, headers: new Headers({ 'content-type': 'text/plain' }) }),
      );
      failScript();
      await vi.waitFor(() => expect(text()).toContain('Fichier : HTTP 404, type text/plain'));
      expect(fetchMock).toHaveBeenCalledWith(url());
      expect(text()).not.toContain('Erreur :');
      expect(text().startsWith("Impossible de charger un fichier de l'application (index-abc123.js).")).toBe(true);
    });

    it("affiche le message exact de l'échec du nouvel essai quand le fichier est lisible", async () => {
      mockFetch(() =>
        Promise.resolve({ ok: true, status: 200, headers: new Headers({ 'content-type': 'text/javascript' }) }),
      );
      failScript();
      await vi.waitFor(() => expect(text()).toContain('Fichier : HTTP 200, type text/javascript'));
      await vi.waitFor(() => expect(text()).toMatch(/\nErreur : .+/));
    });

    it('signale un fichier illisible', async () => {
      mockFetch(() => Promise.reject(new TypeError('Load failed')));
      failScript();
      await vi.waitFor(() =>
        expect(text()).toContain('Lecture du fichier impossible : TypeError: Load failed'),
      );
    });

    it('signale un blocage par la CSP', async () => {
      mockFetch(() => new Promise(() => {}));
      const violation = new Event('securitypolicyviolation') as Event & {
        violatedDirective: string;
        blockedURI: string;
      };
      violation.violatedDirective = 'script-src';
      violation.blockedURI = url();
      document.dispatchEvent(violation);
      failScript();
      expect(text()).toContain('Bloqué par la CSP : script-src → index-abc123.js');
    });

    it("ne tente pas de nouvel essai en module pour un script classique", async () => {
      mockFetch(() =>
        Promise.resolve({ ok: true, status: 200, headers: new Headers({ 'content-type': 'text/javascript' }) }),
      );
      failScript('text/javascript');
      await vi.waitFor(() => expect(text()).toContain('Fichier : HTTP 200'));
      await Promise.resolve();
      expect(text()).not.toContain('Erreur :');
    });

    it("ne diagnostique qu'une fois", async () => {
      const fetchMock = mockFetch(() => new Promise(() => {}));
      failScript();
      failScript();
      expect(fetchMock).toHaveBeenCalledTimes(1);
    });
  });

  it('ignore une ressource externe qui ne se charge pas (police en ligne, Mac hors connexion)', () => {
    const link = document.createElement('link');
    link.href = 'https://fonts.googleapis.com/css2?family=Public+Sans';
    document.body.appendChild(link);
    link.dispatchEvent(new Event('error'));
    expect($('[data-splash-error]').hidden).toBe(true);
  });

  it('affiche une promesse rejetée non gérée et tronque les messages trop longs', () => {
    const event = new Event('unhandledrejection') as Event & { reason: unknown };
    event.reason = new Error('x'.repeat(400));
    window.dispatchEvent(event);
    expect($('[data-splash-error-text]').textContent).toBe(`${'x'.repeat(300)}…`);
  });

  it("n'affiche plus d'erreur une fois le démarrage terminé", () => {
    splashApi().finish();
    window.dispatchEvent(new ErrorEvent('error', { message: 'plus tard' }));
    expect($('[data-splash-error]').hidden).toBe(true);
  });
});
