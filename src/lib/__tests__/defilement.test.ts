import { describe, it, expect, vi, afterEach } from 'vitest';
import { centrerDansLaVue } from '../defilement';

// Safari 13 ignore les options de scrollIntoView : centrage calculé à la main (revue lot O2).
const rect = (top: number, height: number) => ({ top, height, bottom: top + height, left: 0, right: 0, width: 0, x: 0, y: top, toJSON: () => ({}) }) as DOMRect;

afterEach(() => { document.body.innerHTML = ''; });

describe('centrerDansLaVue', () => {
  it('centrerDansLaVue_inScrollableParent_centersElement', () => {
    const zone = document.createElement('div');
    zone.style.overflowY = 'auto';
    const champ = document.createElement('input');
    zone.appendChild(champ);
    document.body.appendChild(zone);
    Object.defineProperty(zone, 'scrollHeight', { value: 2000 });
    Object.defineProperty(zone, 'clientHeight', { value: 400 });
    zone.scrollTop = 100;
    vi.spyOn(zone, 'getBoundingClientRect').mockReturnValue(rect(50, 400));
    vi.spyOn(champ, 'getBoundingClientRect').mockReturnValue(rect(650, 40));
    centrerDansLaVue(champ);
    // 100 + (650 - 50) - (400 - 40) / 2 = 520 : le champ au milieu de la zone.
    expect(zone.scrollTop).toBe(520);
  });

  it('centrerDansLaVue_noScrollableParent_scrollsDocument', () => {
    const champ = document.createElement('input');
    document.body.appendChild(champ);
    const racine = (document.scrollingElement || document.documentElement) as HTMLElement;
    let valeur = 0;
    Object.defineProperty(racine, 'scrollTop', { configurable: true, get: () => valeur, set: v => { valeur = v; } });
    vi.spyOn(champ, 'getBoundingClientRect').mockReturnValue(rect(window.innerHeight, 20));
    centrerDansLaVue(champ);
    expect(valeur).toBe(window.innerHeight - (window.innerHeight - 20) / 2);
    delete (racine as unknown as { scrollTop?: number }).scrollTop;
  });

  it('centrerDansLaVue_nullElement_doesNothing', () => {
    expect(() => centrerDansLaVue(null)).not.toThrow();
  });
});
