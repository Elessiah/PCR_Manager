/**
 * Garde le focus clavier dans la fenêtre modale ouverte (`role="dialog"` + `aria-modal="true"`),
 * pour toutes les fenêtres de l'application : Tab / Maj+Tab bouclent dans la fenêtre au lieu
 * d'atteindre les liens de la barre latérale ou la page derrière le fond.
 *
 * Deux gardes, installées une fois sur le document :
 * - à l'appui sur Tab : du dernier élément on revient au premier (et inversement avec Maj) ;
 * - à l'arrivée du focus hors de la fenêtre par Tab : il y est ramené. Safari (macOS) ne donne pas le
 *   focus aux boutons ni aux liens avec Tab (réglage par défaut) : le dernier élément atteint au
 *   clavier n'est donc pas toujours le dernier de la liste, et le focus sortirait sans cette garde.
 *
 * Fenêtres superposées : seule la dernière du document (la plus récente) garde le focus.
 * Compatible Safari 13 (closest, querySelectorAll, focusin).
 */

const FOCUSABLE =
  'a[href], button:not([disabled]), input:not([disabled]):not([type="hidden"]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

const MODALE = '[role="dialog"][aria-modal="true"], [role="alertdialog"][aria-modal="true"]';

/** Fenêtre modale ouverte au premier plan (la dernière du document), ou null. */
export function modaleOuverte(doc: Document = document): HTMLElement | null {
  const liste = doc.querySelectorAll<HTMLElement>(MODALE);
  return liste.length > 0 ? liste[liste.length - 1] : null;
}

function focalisables(modale: HTMLElement): HTMLElement[] {
  return Array.from(modale.querySelectorAll<HTMLElement>(FOCUSABLE)).filter(el => !el.closest('[hidden], [inert], [aria-hidden="true"]'));
}

/** Installe la garde ; renvoie la fonction qui la retire. */
export function installerGardeFocusModale(doc: Document = document): () => void {
  // Sens du dernier Tab : un focus sorti vers l'avant revient au premier élément, vers l'arrière au dernier.
  let arriere = false;
  // Focus déplacé par Tab (action par défaut de la touche, dans la même tâche). Seul ce focus-là
  // est ramené : une pression de souris dans la fenêtre, que Safari donne au premier ancêtre
  // focalisable (ex. panneau d'onglet `tabIndex=0` qui contient la fenêtre), ne l'est jamais
  // (sinon le calendrier des champs date se fermerait, voir Calendrier.tsx).
  let parTab = false;

  const surTouche = (e: KeyboardEvent) => {
    if (e.key !== 'Tab' || e.altKey || e.ctrlKey || e.metaKey) return;
    arriere = e.shiftKey;
    parTab = true;
    window.setTimeout(() => { parTab = false; }, 0);
    // Fenêtre qui gère déjà son propre piège (useFocusTrap) : rien à faire de plus.
    if (e.defaultPrevented) return;
    const modale = modaleOuverte(doc);
    if (!modale) return;
    const items = focalisables(modale);
    const actif = doc.activeElement;
    if (items.length === 0) {
      e.preventDefault();
      return;
    }
    const premier = items[0];
    const dernier = items[items.length - 1];
    if (!(actif instanceof Node) || !modale.contains(actif)) {
      e.preventDefault();
      (e.shiftKey ? dernier : premier).focus();
    } else if (e.shiftKey && actif === premier) {
      e.preventDefault();
      dernier.focus();
    } else if (!e.shiftKey && actif === dernier) {
      e.preventDefault();
      premier.focus();
    }
  };

  const surFocus = (e: FocusEvent) => {
    if (!parTab) return;
    const modale = modaleOuverte(doc);
    const cible = e.target;
    if (!modale || !(cible instanceof Node) || modale.contains(cible)) return;
    const items = focalisables(modale);
    if (items.length === 0) return;
    (arriere ? items[items.length - 1] : items[0]).focus();
  };

  // Tab écouté sur la fenêtre, donc APRÈS les pièges posés sur le document (useFocusTrap, fenêtre
  // de réinitialisation), même installés plus tard : s'ils ont déjà déplacé le focus
  // (`defaultPrevented`), la garde ne le déplace pas une seconde fois.
  const cibleTouche: Document | Window = doc.defaultView ?? doc;
  cibleTouche.addEventListener('keydown', surTouche as EventListener);
  doc.addEventListener('focusin', surFocus);
  return () => {
    cibleTouche.removeEventListener('keydown', surTouche as EventListener);
    doc.removeEventListener('focusin', surFocus);
  };
}
