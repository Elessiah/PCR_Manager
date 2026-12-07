// Centre un élément dans sa zone défilante (champ en erreur, confirmation d'une section).
// `scrollIntoView({ block: 'center' })` n'accepte un objet d'options qu'à partir de Safari 14 :
// le WebKit de macOS Catalina (Safari 13) le traite comme `scrollIntoView(true)` et place
// l'élément tout en haut, sous l'en-tête collant de la page. Calcul à la main, compatible
// Safari 13 (getComputedStyle, getBoundingClientRect, document.scrollingElement).

function zoneDefilante(el: HTMLElement): HTMLElement | null {
  let parent = el.parentElement;
  while (parent) {
    const oy = window.getComputedStyle(parent).overflowY;
    if ((oy === 'auto' || oy === 'scroll') && parent.scrollHeight > parent.clientHeight) return parent;
    parent = parent.parentElement;
  }
  return null;
}

export function centrerDansLaVue(el: HTMLElement | null | undefined): void {
  if (!el || typeof el.getBoundingClientRect !== 'function') return;
  const r = el.getBoundingClientRect();
  const zone = zoneDefilante(el);
  if (zone) {
    const z = zone.getBoundingClientRect();
    zone.scrollTop += r.top - z.top - (zone.clientHeight - r.height) / 2;
    return;
  }
  const racine = (document.scrollingElement || document.documentElement) as HTMLElement;
  racine.scrollTop += r.top - (window.innerHeight - r.height) / 2;
}
