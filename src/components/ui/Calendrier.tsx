import React, { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { ChevronLeft, ChevronRight } from 'lucide-react';
import { cn } from '../../lib/cn';
import { ANNEE_MIN, isValidIsoDate, todayIso } from '../../lib/dates';
import {
  JOURS_FR, MOIS_FR, ajouterJours, ajouterMois, allerA, borner, bornesEffectives, horsBornes,
  isoFromParts, isoParts, joursDansMois, rangJourSemaine, semainesDuMois,
} from '../../lib/calendrier';

export interface CalendrierProps {
  /** Date sélectionnée (ISO), ou null : le calendrier s'ouvre alors sur aujourd'hui. */
  valeur: string | null;
  min?: string;
  max?: string;
  /** Élément sous lequel le calendrier s'affiche (le champ de saisie). */
  ancreRef: React.RefObject<HTMLElement | null>;
  /** Zone dont un clic ne ferme pas le calendrier (champ + bouton + calendrier). */
  zoneRef: React.RefObject<HTMLElement | null>;
  onSelect: (iso: string) => void;
  /** Fermeture sans choix ; `rendreFocus` : rendre le focus au bouton (Échap). */
  onClose: (rendreFocus: boolean) => void;
  id?: string;
}

const MARGE = 8;

/**
 * Calendrier intégré (popover) du champ date : remplace le sélecteur natif, absent ou
 * inopérant dans le WebKit des Mac anciens (`showPicker()` n'existe qu'à partir de Safari 16).
 * Positionné en `fixed` pour ne pas être rogné par une modale ou un conteneur défilant,
 * tout en restant dans le DOM du champ (piège à focus des modales, Échap, clic extérieur).
 */
export function Calendrier({ valeur, min, max, ancreRef, zoneRef, onSelect, onClose, id }: CalendrierProps) {
  const today = todayIso();
  // Navigation bornée à min / max et aux années acceptées (jamais d'année à 3 ou 5 chiffres).
  const bornes = bornesEffectives(min, max);
  const [focus, setFocusBrut] = useState(() =>
    borner(valeur && isValidIsoDate(valeur) ? valeur : today, bornes.min, bornes.max),
  );
  const setFocus = (calcul: (f: string) => string) =>
    setFocusBrut(f => borner(calcul(f), bornes.min, bornes.max));
  const popRef = useRef<HTMLDivElement>(null);
  const grilleRef = useRef<HTMLTableElement>(null);
  /** Le focus doit suivre le jour actif (ouverture, navigation au clavier dans la grille). */
  const suivreFocus = useRef(true);
  const titreId = useId();

  const { annee, mois } = isoParts(focus);
  const semaines = semainesDuMois(annee, mois);
  const precedentImpossible = isoFromParts(annee, mois, 1) <= bornes.min;
  const suivantImpossible = isoFromParts(annee, mois, joursDansMois(annee, mois)) >= bornes.max;

  // Années proposées : de la borne min (ou 120 ans en arrière, dates de naissance) à la borne max (ou +30 ans).
  const anneeCourante = isoParts(today).annee;
  let anneeDebut = Math.max(isoParts(bornes.min).annee, min && isValidIsoDate(min) ? ANNEE_MIN : anneeCourante - 120);
  let anneeFin = Math.min(isoParts(bornes.max).annee, max && isValidIsoDate(max) ? Infinity : anneeCourante + 30);
  anneeDebut = Math.min(anneeDebut, annee);
  anneeFin = Math.max(anneeFin, annee);
  const annees: number[] = [];
  for (let a = anneeFin; a >= anneeDebut; a--) annees.push(a);

  // Position : sous le champ (au-dessus s'il manque de place), dans la fenêtre.
  useLayoutEffect(() => {
    const placer = (e?: Event) => {
      const pop = popRef.current;
      const ancre = ancreRef.current;
      if (!pop || !ancre) return;
      const a = ancre.getBoundingClientRect();
      // Champ sorti de la vue (fenêtre ou conteneur défilant) : le calendrier se ferme.
      const conteneur = e && e.target instanceof Element && e.target.contains(ancre) ? e.target.getBoundingClientRect() : null;
      if (e && (a.bottom < 0 || a.top > window.innerHeight || (conteneur && (a.bottom < conteneur.top || a.top > conteneur.bottom)))) {
        onClose(false);
        return;
      }
      const w = pop.offsetWidth;
      const h = pop.offsetHeight;
      const vw = window.innerWidth;
      const vh = window.innerHeight;
      let top = a.bottom + 4;
      if (top + h > vh - MARGE) {
        top = a.top - 4 - h >= MARGE ? a.top - 4 - h : Math.max(MARGE, vh - MARGE - h);
      }
      const left = Math.max(MARGE, Math.min(a.left, vw - MARGE - w));
      pop.style.top = `${top}px`;
      pop.style.left = `${left}px`;
      // Un ancêtre transformé déplace le repère de `fixed` : on compense l'écart mesuré.
      const r = pop.getBoundingClientRect();
      const dx = r.left - left;
      const dy = r.top - top;
      if (dx || dy) {
        pop.style.left = `${left - dx}px`;
        pop.style.top = `${top - dy}px`;
      }
    };
    placer();
    const surResize = () => placer();
    window.addEventListener('resize', surResize);
    window.addEventListener('scroll', placer, true);
    return () => {
      window.removeEventListener('resize', surResize);
      window.removeEventListener('scroll', placer, true);
    };
  });

  // Le focus suit le jour actif quand il a été déplacé au clavier (ou à l'ouverture), ou quand
  // il a été perdu : Safari ne donne pas le focus aux boutons cliqués, et le jour qui l'avait
  // disparaît au changement de mois ; sans cela Échap et les flèches ne répondraient plus.
  useEffect(() => {
    const actif = document.activeElement;
    const perdu = !actif || actif === document.body;
    if (!suivreFocus.current && !perdu) return;
    suivreFocus.current = false;
    grilleRef.current?.querySelector<HTMLButtonElement>(`button[data-date="${focus}"]`)?.focus();
  }, [focus]);

  // Date tapée dans le champ pendant l'ouverture : le calendrier affiche son mois.
  useEffect(() => {
    if (valeur && isValidIsoDate(valeur)) setFocus(() => valeur);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [valeur]);

  // Échap ferme le calendrier seulement, jamais la modale qui le contient : écouté en capture
  // sur la fenêtre (avant les écouteurs des modales), où que soit le focus (champ, page).
  useEffect(() => {
    const surEchap = (e: KeyboardEvent) => {
      if (e.key !== 'Escape') return;
      e.preventDefault();
      e.stopPropagation();
      // Focus rendu au bouton calendrier, sauf si l'utilisateur est revenu dans le champ.
      const actif = document.activeElement;
      const ailleurs = !!actif && actif !== document.body && !(popRef.current && popRef.current.contains(actif));
      onClose(!ailleurs);
    };
    window.addEventListener('keydown', surEchap, true);
    return () => window.removeEventListener('keydown', surEchap, true);
  }, [onClose]);

  // Clic (ou toucher) en dehors : fermeture sans déplacer le focus.
  useEffect(() => {
    const dehors = (e: Event) => {
      const zone = zoneRef.current;
      if (zone && e.target instanceof Node && !zone.contains(e.target)) onClose(false);
    };
    document.addEventListener('mousedown', dehors);
    document.addEventListener('touchstart', dehors);
    return () => {
      document.removeEventListener('mousedown', dehors);
      document.removeEventListener('touchstart', dehors);
    };
  }, [zoneRef, onClose]);

  const choisir = (iso: string) => {
    if (horsBornes(iso, bornes.min, bornes.max)) return;
    onSelect(iso);
  };

  const deplacer = (iso: string) => {
    suivreFocus.current = true;
    setFocus(() => iso);
  };

  const surToucheGrille = (e: React.KeyboardEvent) => {
    let cible: string;
    switch (e.key) {
      case 'ArrowLeft': cible = ajouterJours(focus, -1); break;
      case 'ArrowRight': cible = ajouterJours(focus, 1); break;
      case 'ArrowUp': cible = ajouterJours(focus, -7); break;
      case 'ArrowDown': cible = ajouterJours(focus, 7); break;
      case 'PageUp': cible = ajouterMois(focus, e.shiftKey ? -12 : -1); break;
      case 'PageDown': cible = ajouterMois(focus, e.shiftKey ? 12 : 1); break;
      case 'Home': cible = ajouterJours(focus, -rangJourSemaine(focus)); break;
      case 'End': cible = ajouterJours(focus, 6 - rangJourSemaine(focus)); break;
      // Entrée / Espace : activation native du bouton du jour (type="button" : aucun envoi de formulaire).
      default:
        return;
    }
    e.preventDefault();
    deplacer(cible);
  };

  // Clic (ou toucher) dans le calendrier. Safari (macOS) ne donne jamais le focus à un bouton
  // cliqué : au `mousedown`, il le donne au premier ancêtre focalisable (ex. le panneau d'onglet
  // `tabIndex=0` de la fiche appareil, qui contient les fenêtres de saisie), hors du champ. Le
  // calendrier perdait alors le focus vers « l'extérieur » et se fermait avant le `click` : le
  // jour cliqué n'était jamais choisi. Les boutons ne prennent donc plus le focus à la pression
  // (`preventDefault`, comme Safari, dans tous les navigateurs). Seules les listes mois / année
  // gardent leur pression native (sinon leur menu ne s'ouvre pas) : la perte de focus qu'elles
  // causent ne ferme pas le calendrier, et le focus revient au jour actif après le choix.
  const pressionListe = useRef(false);
  const surPression = (e: React.MouseEvent | React.TouchEvent) => {
    const cible = e.target;
    if (!(cible instanceof Element)) return;
    if (cible.closest('select')) {
      pressionListe.current = true;
      // La perte de focus suit la pression dans la même tâche : le drapeau tombe juste après.
      window.setTimeout(() => { pressionListe.current = false; }, 0);
    } else if (e.type === 'mousedown') {
      e.preventDefault();
    }
  };

  const sortiVers = useCallback((suivant: EventTarget | null) => {
    if (pressionListe.current) return;
    const zone = zoneRef.current;
    if (suivant instanceof Node && zone && !zone.contains(suivant)) onClose(false);
  }, [zoneRef, onClose]);

  const surFocusSortant = (e: React.FocusEvent) => sortiVers(e.relatedTarget);

  // Focus arrivé hors du champ et du calendrier sans en partir (ex. Tab depuis le panneau qui
  // l'a reçu lors d'une pression sur une liste sous Safari) : le calendrier se ferme aussi.
  useEffect(() => {
    const surFocusEntrant = (e: FocusEvent) => sortiVers(e.target);
    document.addEventListener('focusin', surFocusEntrant);
    return () => document.removeEventListener('focusin', surFocusEntrant);
  }, [sortiVers]);

  // Mois ou année choisi dans une liste : le focus revient au jour actif (flèches, Échap, Tab).
  const choisirMoisAnnee = (calcul: (f: string) => string) => {
    suivreFocus.current = true;
    setFocus(calcul);
  };

  const aujourdhuiHorsBornes = horsBornes(today, bornes.min, bornes.max);
  const titre = `${MOIS_FR[mois]} ${annee}`;

  return (
    <div
      ref={popRef}
      id={id}
      role="dialog"
      aria-modal="false"
      aria-label="Calendrier"
      onBlur={surFocusSortant}
      onMouseDown={surPression}
      onTouchStart={surPression}
      style={{ position: 'fixed', top: 0, left: 0 }}
      className="z-60 w-72 rounded-lg border border-border bg-surface p-3 text-text shadow-lg"
    >
      <div className="flex items-center justify-between mb-2">
        <button
          type="button"
          onClick={() => setFocus(f => ajouterMois(f, -1))}
          disabled={precedentImpossible}
          className="p-1.5 rounded text-textMuted hover:text-text hover:bg-surfaceHover disabled:opacity-40 disabled:cursor-not-allowed"
          aria-label="Mois précédent"
          title="Mois précédent"
        >
          <ChevronLeft className="w-4 h-4" aria-hidden="true" />
        </button>
        <div className="flex items-center">
          <select
            aria-label="Mois"
            value={mois}
            onChange={e => { const m = Number(e.target.value); choisirMoisAnnee(f => allerA(f, annee, m)); }}
            className="mr-1 rounded border border-border bg-surface px-1 py-0.5 text-sm text-text"
          >
            {MOIS_FR.map((m, i) => (
              <option key={m} value={i}>{m}</option>
            ))}
          </select>
          <select
            aria-label="Année"
            value={annee}
            onChange={e => { const a = Number(e.target.value); choisirMoisAnnee(f => allerA(f, a, mois)); }}
            className="rounded border border-border bg-surface px-1 py-0.5 text-sm text-text tabular-nums"
          >
            {annees.map(a => (
              <option key={a} value={a}>{a}</option>
            ))}
          </select>
        </div>
        <button
          type="button"
          onClick={() => setFocus(f => ajouterMois(f, 1))}
          disabled={suivantImpossible}
          className="p-1.5 rounded text-textMuted hover:text-text hover:bg-surfaceHover disabled:opacity-40 disabled:cursor-not-allowed"
          aria-label="Mois suivant"
          title="Mois suivant"
        >
          <ChevronRight className="w-4 h-4" aria-hidden="true" />
        </button>
      </div>
      <p id={titreId} aria-live="polite" className="sr-only">{titre}</p>
      <table ref={grilleRef} role="grid" aria-labelledby={titreId} className="w-full border-collapse text-sm" onKeyDown={surToucheGrille}>
        <thead>
          <tr>
            {JOURS_FR.map(([abr, nom]) => (
              <th key={abr} scope="col" abbr={nom} className="pb-1 text-center text-[11px] font-medium text-textSoft">
                {abr}
              </th>
            ))}
          </tr>
        </thead>
        <tbody>
          {semaines.map(semaine => (
            <tr key={semaine[0]}>
              {semaine.map(iso => {
                const p = isoParts(iso);
                const autreMois = p.mois !== mois;
                const desactive = horsBornes(iso, bornes.min, bornes.max);
                const choisi = iso === valeur;
                const estAujourdhui = iso === today;
                return (
                  <td key={iso} role="gridcell" aria-selected={choisi} className="p-0.5 text-center">
                    <button
                      type="button"
                      data-date={iso}
                      tabIndex={iso === focus ? 0 : -1}
                      aria-disabled={desactive || undefined}
                      aria-current={estAujourdhui ? 'date' : undefined}
                      aria-label={`${JOURS_FR[rangJourSemaine(iso)][1]} ${p.jour} ${MOIS_FR[p.mois]} ${p.annee}`}
                      onClick={() => {
                        setFocus(() => iso);
                        choisir(iso);
                      }}
                      className={cn(
                        'w-8 h-8 rounded tabular-nums focus:outline-hidden focus:ring-2 focus:ring-accent',
                        autreMois ? 'text-textSoft' : 'text-text',
                        estAujourdhui && !choisi && 'font-semibold border border-accent',
                        choisi ? 'bg-accent text-white' : !desactive && 'hover:bg-surfaceHover',
                        desactive && 'opacity-40 cursor-not-allowed line-through',
                      )}
                    >
                      {p.jour}
                    </button>
                  </td>
                );
              })}
            </tr>
          ))}
        </tbody>
      </table>
      <div className="mt-2 flex justify-between">
        <button
          type="button"
          onClick={() => choisir(today)}
          disabled={aujourdhuiHorsBornes}
          className="rounded px-2 py-1 text-xs text-accent hover:bg-surfaceHover disabled:opacity-40 disabled:cursor-not-allowed"
        >
          Aujourd'hui
        </button>
        <button
          type="button"
          onClick={() => onClose(true)}
          className="rounded px-2 py-1 text-xs text-textMuted hover:bg-surfaceHover"
        >
          Fermer
        </button>
      </div>
    </div>
  );
}
