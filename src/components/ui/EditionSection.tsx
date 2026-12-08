// Édition « en place », section par section (lot O) : chaque carte a son propre bouton
// « Modifier » dans son en-tête, qui ne passe en édition QUE cette carte, avec « Annuler » /
// « Enregistrer » dans la carte. Une seule carte en édition à la fois : si la carte ouverte a
// des modifications non enregistrées, ouvrir une autre carte ou quitter la page (lien de la
// barre latérale) demande d'abord confirmation, dans la carte ouverte.
// Entrée enregistre (formulaire), Échap annule ; le focus va au premier champ à l'ouverture
// et revient au bouton « Modifier » après l'enregistrement ou l'annulation.
// Compatible Safari 13 (WKWebView de macOS Catalina) : pas de <dialog>, pas de window.confirm,
// Element.closest seulement ; centrage à la main (`centrerDansLaVue`, options de scrollIntoView
// ignorées avant Safari 14).
import React, { createContext, useCallback, useContext, useEffect, useMemo, useRef, useState } from 'react';
import { useLocation, useNavigate } from 'react-router';
import { AlertTriangle, Pencil, Save } from 'lucide-react';
import { Button } from './Button';
import { Card, CardBody, CardHead, CardTitle } from './Card';
import { FormError } from './FormField';
import { cn } from '../../lib/cn';
import { centrerDansLaVue } from '../../lib/defilement';

type Demande =
  | { kind: 'section'; id: string; titre: string }
  | { kind: 'navigation'; href: string; libelle?: string; replace?: boolean; focus?: string; avant?: () => void; memePage?: boolean };

interface EditionSectionsCtx {
  /** Section en édition (une seule à la fois), ou null. */
  active: string | null;
  /** Changement demandé alors que la section ouverte a des modifications non enregistrées. */
  demande: Demande | null;
  demarrer: (id: string, titre: string) => void;
  terminer: (id: string) => void;
  signalerModifie: (id: string, modifie: boolean) => void;
  /** Un enregistrement est en cours dans la page (n'importe quelle section). */
  occupe: boolean;
  signalerEnCours: (id: string, enCours: boolean) => void;
  abandonner: () => void;
  continuer: () => void;
}

const Ctx = createContext<EditionSectionsCtx | null>(null);

export const idBoutonModifier = (id: string) => `modifier-${id}`;
export const idFormulaireSection = (id: string) => `section-${id}-form`;

/**
 * Garde de navigation de la page ouverte (une seule page à la fois) : les navigations par
 * `navigate()` hors de la page (actions de la cloche, `Topbar.tsx`) passent par
 * `demanderNavigation`, qui rend false et affiche la confirmation si une section a des
 * modifications non enregistrées.
 */
let gardeNavigation: ((href: string, options?: OptionsNavigation) => boolean) | null = null;

export interface OptionsNavigation {
  /** Texte du bouton d'abandon (défaut « Abandonner et quitter la page »). */
  libelle?: string;
  /** Remplace l'entrée de l'historique (changement d'onglet de la fiche), comme sans saisie. */
  replace?: boolean;
  /** id de l'élément à focaliser après la navigation (ex. l'onglet ouvert). */
  focus?: string;
  /**
   * Action faite juste avant la navigation, une fois la saisie abandonnée (ex. changement
   * d'établissement actif, lot T). Avec elle, la confirmation s'affiche même si `href` est la
   * page ouverte : l'action la remplace (et perdrait la saisie).
   */
  avant?: () => void;
}

/**
 * true : la navigation peut avoir lieu ; false : confirmation affichée dans la section ouverte
 * (`options` : libellé du bouton d'abandon, historique, focus après l'abandon ; ex. changement
 * d'onglet de la fiche, lot O2).
 */
export function demanderNavigation(href: string, options?: OptionsNavigation): boolean {
  return gardeNavigation ? gardeNavigation(href, options) : true;
}

/** Lien interne cliqué (barre latérale…) : chemin cible, ou null s'il ne faut pas l'intercepter. */
export function cibleLienInterne(e: MouseEvent): string | null {
  if (e.defaultPrevented || e.button !== 0 || e.metaKey || e.ctrlKey || e.shiftKey || e.altKey) return null;
  const cible = e.target instanceof Element ? e.target.closest('a[href]') : null;
  if (!(cible instanceof HTMLAnchorElement)) return null;
  if ((cible.target && cible.target !== '_self') || cible.hasAttribute('download')) return null;
  if (cible.origin !== window.location.origin) return null;
  return `${cible.pathname}${cible.search}${cible.hash}`;
}

export function EditionSectionsProvider({ children }: { children: React.ReactNode }) {
  const navigate = useNavigate();
  const location = useLocation();
  const [active, setActive] = useState<string | null>(null);
  const [modifie, setModifie] = useState(false);
  const [demande, setDemande] = useState<Demande | null>(null);
  // Sections dont l'enregistrement est en cours : tant qu'il y en a une, aucune section ne
  // s'ouvre et la saisie envoyée n'est pas abandonnée (une erreur resterait sinon sans champ
  // à corriger, la saisie perdue).
  const [enregistrements, setEnregistrements] = useState<string[]>([]);
  const occupe = enregistrements.length > 0;
  // Valeurs à jour pour les rappels (évite de recréer les fonctions à chaque frappe).
  const etat = useRef({ active, modifie, demande, occupe });
  etat.current = { active, modifie, demande, occupe };

  const demarrer = useCallback((id: string, titre: string) => {
    const { active: ouverte, modifie: aModifs, occupe: enCours } = etat.current;
    if (ouverte === id || enCours) return;
    if (ouverte !== null && aModifs) {
      setDemande({ kind: 'section', id, titre });
      return;
    }
    setDemande(null);
    setModifie(false);
    setActive(id);
  }, []);

  const terminer = useCallback((id: string) => {
    if (etat.current.active !== id) return;
    setDemande(null);
    setModifie(false);
    setActive(null);
  }, []);

  const signalerModifie = useCallback((id: string, m: boolean) => {
    if (etat.current.active === id) setModifie(m);
  }, []);

  const signalerEnCours = useCallback((id: string, enCours: boolean) => {
    setEnregistrements(prev => {
      const present = prev.indexOf(id) >= 0;
      if (enCours === present) return prev;
      return enCours ? prev.concat(id) : prev.filter(x => x !== id);
    });
  }, []);

  const abandonner = useCallback(() => {
    const d = etat.current.demande;
    if (!d || etat.current.occupe) return;
    setDemande(null);
    setModifie(false);
    if (d.kind === 'section') {
      setActive(d.id);
    } else {
      setActive(null);
      // Après le rendu : la page quitte l'édition, puis la navigation a lieu.
      setTimeout(() => {
        d.avant?.();
        if (!d.memePage) navigate(d.href, d.replace ? { replace: true } : undefined);
        const focus = d.focus;
        if (focus) setTimeout(() => document.getElementById(focus)?.focus(), 0);
      }, 0);
    }
  }, [navigate]);

  const continuer = useCallback(() => setDemande(null), []);

  // Quitter la page par un lien interne avec des modifications non enregistrées : confirmation.
  // Écouté en capture sur le document, avant le gestionnaire de clic de React Router (qui
  // ignore un clic dont l'action par défaut est annulée).
  const chemin = `${location.pathname}${location.search}${location.hash}`;
  useEffect(() => {
    if (active === null || !modifie) return;
    const surClic = (e: MouseEvent) => {
      const href = cibleLienInterne(e);
      if (href === null || href === chemin) return;
      e.preventDefault();
      setDemande({ kind: 'navigation', href });
    };
    const garde = (href: string, options?: OptionsNavigation) => {
      if (href === chemin && !options?.avant) return true;
      setDemande({ kind: 'navigation', href, ...options, memePage: href === chemin });
      return false;
    };
    document.addEventListener('click', surClic, true);
    gardeNavigation = garde;
    return () => {
      document.removeEventListener('click', surClic, true);
      if (gardeNavigation === garde) gardeNavigation = null;
    };
  }, [active, modifie, chemin]);

  const valeur = useMemo<EditionSectionsCtx>(
    () => ({ active, demande, demarrer, terminer, signalerModifie, occupe, signalerEnCours, abandonner, continuer }),
    [active, demande, demarrer, terminer, signalerModifie, occupe, signalerEnCours, abandonner, continuer],
  );
  return <Ctx.Provider value={valeur}>{children}</Ctx.Provider>;
}

export function useEditionSections(): EditionSectionsCtx {
  const ctx = useContext(Ctx);
  if (!ctx) throw new Error('useEditionSections : EditionSectionsProvider manquant');
  return ctx;
}

/** Avertissement « modifications non enregistrées », affiché dans la section ouverte. */
function GardeModifications({ titre }: { titre: string }) {
  const { demande, abandonner, continuer: fermer, occupe } = useEditionSections();
  const zone = useRef<HTMLDivElement>(null);
  const premier = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    if (!demande) return;
    centrerDansLaVue(zone.current);
    premier.current?.focus();
  }, [demande]);

  // Retour à la saisie : le bouton qui avait le focus disparaît, le focus revient au premier
  // champ de la section au lieu de se perdre dans la page.
  const continuer = () => {
    const formulaire = zone.current?.closest('form');
    fermer();
    setTimeout(() => {
      const champ = formulaire?.querySelector<HTMLElement>('input:not([disabled]), select:not([disabled]), textarea:not([disabled])');
      champ?.focus();
    }, 0);
  };

  if (!demande) return null;
  const libelleAbandon = demande.kind === 'section'
    ? `Abandonner et modifier « ${demande.titre} »`
    : demande.libelle || 'Abandonner et quitter la page';
  return (
    <div
      ref={zone}
      role="alert"
      className="flex items-start p-3 rounded border border-warnBorder bg-warnBg text-sm text-warn"
      onKeyDown={e => {
        if (e.key !== 'Escape') return;
        // Échap ici revient à la saisie (n'annule pas la section).
        e.preventDefault();
        e.stopPropagation();
        continuer();
      }}
    >
      <AlertTriangle className="w-4 h-4 mt-0.5 mr-2 shrink-0" aria-hidden="true" />
      <div className="leading-snug">
        <p>Les modifications de « {titre} » ne sont pas enregistrées.</p>
        <div className="flex flex-wrap items-center mt-2">
          <Button ref={premier} type="button" size="sm" className="mr-2 mb-1" disabled={occupe} onClick={abandonner}>
            {libelleAbandon}
          </Button>
          <Button type="button" size="sm" variant="ghost" className="mb-1" onClick={continuer}>
            Continuer la saisie
          </Button>
        </div>
      </div>
    </div>
  );
}

interface SectionEditableProps {
  /** Identifiant court et unique dans la page (ex. « identification »). */
  id: string;
  titre: string;
  className?: string;
  /** La saisie diffère des valeurs enregistrées (garde avant de quitter la section). */
  modifie: boolean;
  /** Id du premier champ, qui reçoit le focus à l'ouverture. */
  premierChamp: string;
  /** Enregistrement en cours de cette section : ses boutons et le « Modifier » de toutes les sections sont désactivés. */
  enCours?: boolean;
  /** Erreur générale de la section (validation ou backend). */
  erreur?: string | null;
  /** Remise à zéro de la saisie (appelée à l'annulation, Échap compris). */
  onAnnuler?: () => void;
  onEnregistrer: () => void;
  /** Contenu du formulaire (lecture ou édition, selon `useEditionSections().active`). */
  children: React.ReactNode;
  /** Contenu hors formulaire, après lui (statut, documents PDF…). */
  apres?: React.ReactNode;
  /** Classes du corps de la carte. */
  bodyClassName?: string;
}

/**
 * Carte éditable en place : en-tête avec « Modifier », formulaire propre à la carte
 * (Entrée enregistre, Échap annule), « Annuler » / « Enregistrer » en bas du formulaire.
 */
export function SectionEditable({
  id, titre, className, modifie, premierChamp, enCours = false, erreur, onAnnuler, onEnregistrer, children, apres, bodyClassName,
}: SectionEditableProps) {
  const { active, demarrer, terminer, signalerModifie, occupe, signalerEnCours } = useEditionSections();
  const enEdition = active === id;
  const titreId = `section-${id}-titre`;

  useEffect(() => {
    signalerEnCours(id, enCours);
  }, [id, enCours, signalerEnCours]);
  useEffect(() => () => signalerEnCours(id, false), [id, signalerEnCours]);

  useEffect(() => {
    if (enEdition) signalerModifie(id, modifie);
  }, [enEdition, modifie, id, signalerModifie]);

  // Focus : premier champ à l'ouverture ; bouton « Modifier » à la fermeture, sauf si une autre
  // section vient de s'ouvrir (elle prend le focus).
  const etaitEnEdition = useRef(enEdition);
  const activeRef = useRef(active);
  activeRef.current = active;
  // Le retour au bouton attend qu'il soit de nouveau actif (fin de l'enregistrement) : un bouton
  // désactivé ne prend pas le focus.
  const focusModifierEnAttente = useRef(false);
  const modifierDesactive = enCours || occupe;
  useEffect(() => {
    if (enEdition && !etaitEnEdition.current) {
      focusModifierEnAttente.current = false;
      // Sauf si l'utilisateur a déjà placé le focus ailleurs (clic dans un autre champ juste
      // après « Modifier ») : la frappe commencée ne doit pas finir dans le premier champ.
      setTimeout(() => {
        const actif = document.activeElement;
        if (actif && actif !== document.body && document.body.contains(actif)) return;
        const champ = document.getElementById(premierChamp);
        champ?.focus();
        // Le focus peut laisser le champ sous l'en-tête collant (la page se raccourcit quand
        // la section précédente se referme) : le recentrer dans ce cas seulement.
        if (champ) {
          const r = champ.getBoundingClientRect();
          if (r.top < 80 || r.bottom > window.innerHeight) centrerDansLaVue(champ);
        }
      }, 0);
    } else if (!enEdition && etaitEnEdition.current) {
      focusModifierEnAttente.current = true;
    }
    etaitEnEdition.current = enEdition;
    if (focusModifierEnAttente.current && !enEdition && !modifierDesactive) {
      focusModifierEnAttente.current = false;
      setTimeout(() => {
        if (activeRef.current === null) document.getElementById(idBoutonModifier(id))?.focus();
      }, 0);
    }
  }, [enEdition, premierChamp, id, modifierDesactive]);

  const annuler = () => {
    if (enCours) return;
    onAnnuler?.();
    terminer(id);
  };

  return (
    <Card className={className} role="region" aria-labelledby={titreId}>
      {/* Hauteur fixe de l'en-tête : il ne se contracte pas quand « Modifier » disparaît. */}
      <CardHead className="min-h-[65px]">
        <CardTitle id={titreId}>{titre}</CardTitle>
        {!enEdition && (
          <Button
            id={idBoutonModifier(id)}
            type="button"
            size="sm"
            className="inline-flex items-center"
            aria-label={`Modifier — ${titre}`}
            disabled={modifierDesactive}
            onClick={() => demarrer(id, titre)}
          >
            <Pencil size={13} className="mr-1.5" aria-hidden="true" /> Modifier
          </Button>
        )}
      </CardHead>
      <CardBody className={cn('space-y-3.5', bodyClassName)}>
        <form
          id={idFormulaireSection(id)}
          noValidate
          className="space-y-3.5"
          aria-labelledby={titreId}
          onSubmit={e => {
            e.preventDefault();
            if (enEdition && !enCours) onEnregistrer();
          }}
          onKeyDown={e => {
            if (e.key !== 'Escape' || !enEdition || e.defaultPrevented) return;
            e.preventDefault();
            annuler();
          }}
        >
          {children}
          {enEdition && <GardeModifications titre={titre} />}
          {enEdition && <FormError>{erreur}</FormError>}
          {enEdition && (
            <div className="flex justify-end">
              <Button type="button" variant="ghost" className="mr-2" disabled={enCours} onClick={annuler}>
                Annuler
              </Button>
              <Button type="submit" variant="primary" className="inline-flex items-center" disabled={enCours}>
                <Save size={14} className="mr-2" aria-hidden="true" />
                {enCours ? 'Enregistrement…' : 'Enregistrer'}
              </Button>
            </div>
          )}
        </form>
        {apres}
      </CardBody>
    </Card>
  );
}
