import React, { useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { ChevronLeft, ChevronRight } from 'lucide-react';
import { cn } from '../../lib/cn';
import { ANNEE_MIN, isValidIsoDate, todayIso } from '../../lib/dates';
import {
  JOURS_FR, MOIS_FR, ajouterJours, ajouterMois, allerA, borner, horsBornes, isoParts,
  rangJourSemaine, semainesDuMois,
} from '../../lib/calendrier';

export interface CalendrierProps {
  /** Date sélectionnée (ISO), ou null : le calendrier s'ouvre alors sur aujourd'hui. */
  valeur: string | null;
  min?: string;
  max?: string;
  /** Élément sous lequel le calendrier s'affiche (le champ de saisie). */
  ancreRef: React.RefObject<HTMLElement>;
  /** Zone dont un clic ne ferme pas le calendrier (champ + bouton + calendrier). */
  zoneRef: React.RefObject<HTMLElement>;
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
  const [focus, setFocus] = useState(() =>
    borner(valeur && isValidIsoDate(valeur) ? valeur : today, min, max),
  );
  const popRef = useRef<HTMLDivElement>(null);
  const grilleRef = useRef<HTMLTableElement>(null);
  /** Le focus doit suivre le jour actif (ouverture, navigation au clavier dans la grille). */
  const suivreFocus = useRef(true);
  const titreId = useId();

  const { annee, mois } = isoParts(focus);
  const semaines = semainesDuMois(annee, mois);

  // Années proposées : de la borne min (ou 120 ans en arrière, dates de naissance) à la borne max (ou +30 ans).
  const anneeCourante = isoParts(today).annee;
  let anneeDebut = min && isValidIsoDate(min) ? isoParts(min).annee : Math.max(ANNEE_MIN, anneeCourante - 120);
  let anneeFin = max && isValidIsoDate(max) ? isoParts(max).annee : anneeCourante + 30;
  anneeDebut = Math.min(anneeDebut, annee);
  anneeFin = Math.max(anneeFin, annee);
  const annees: number[] = [];
  for (let a = anneeFin; a >= anneeDebut; a--) annees.push(a);

  // Position : sous le champ (au-dessus s'il manque de place), dans la fenêtre.
  useLayoutEffect(() => {
    const placer = () => {
      const pop = popRef.current;
      const ancre = ancreRef.current;
      if (!pop || !ancre) return;
      const a = ancre.getBoundingClientRect();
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
    window.addEventListener('resize', placer);
    window.addEventListener('scroll', placer, true);
    return () => {
      window.removeEventListener('resize', placer);
      window.removeEventListener('scroll', placer, true);
    };
  });

  // Le focus suit le jour actif quand il a été déplacé au clavier (ou à l'ouverture).
  useEffect(() => {
    if (!suivreFocus.current) return;
    suivreFocus.current = false;
    grilleRef.current?.querySelector<HTMLButtonElement>(`button[data-date="${focus}"]`)?.focus();
  }, [focus]);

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
    if (horsBornes(iso, min, max)) return;
    onSelect(iso);
  };

  const deplacer = (iso: string) => {
    suivreFocus.current = true;
    setFocus(iso);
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

  const surTouche = (e: React.KeyboardEvent) => {
    if (e.key === 'Escape') {
      // Échap ferme le calendrier seulement, pas la modale qui le contient.
      e.preventDefault();
      e.stopPropagation();
      onClose(true);
    }
  };

  const surFocusSortant = (e: React.FocusEvent) => {
    const suivant = e.relatedTarget;
    const zone = zoneRef.current;
    if (suivant instanceof Node && zone && !zone.contains(suivant)) onClose(false);
  };

  const aujourdhuiHorsBornes = horsBornes(today, min, max);
  const titre = `${MOIS_FR[mois]} ${annee}`;

  return (
    <div
      ref={popRef}
      id={id}
      role="dialog"
      aria-modal="false"
      aria-label="Calendrier"
      onKeyDown={surTouche}
      onBlur={surFocusSortant}
      style={{ position: 'fixed', top: 0, left: 0 }}
      className="z-[60] w-72 rounded-lg border border-border bg-surface p-3 text-text shadow-lg"
    >
      <div className="flex items-center justify-between mb-2">
        <button
          type="button"
          onClick={() => setFocus(f => ajouterMois(f, -1))}
          className="p-1.5 rounded text-textMuted hover:text-text hover:bg-surfaceHover"
          aria-label="Mois précédent"
          title="Mois précédent"
        >
          <ChevronLeft className="w-4 h-4" aria-hidden="true" />
        </button>
        <div className="flex items-center">
          <select
            aria-label="Mois"
            value={mois}
            onChange={e => setFocus(f => allerA(f, annee, Number(e.target.value)))}
            className="mr-1 rounded border border-border bg-surface px-1 py-0.5 text-sm text-text"
          >
            {MOIS_FR.map((m, i) => (
              <option key={m} value={i}>{m}</option>
            ))}
          </select>
          <select
            aria-label="Année"
            value={annee}
            onChange={e => setFocus(f => allerA(f, Number(e.target.value), mois))}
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
          className="p-1.5 rounded text-textMuted hover:text-text hover:bg-surfaceHover"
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
                const desactive = horsBornes(iso, min, max);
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
                        setFocus(iso);
                        choisir(iso);
                      }}
                      className={cn(
                        'w-8 h-8 rounded tabular-nums focus:outline-none focus:ring-2 focus:ring-accent',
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
