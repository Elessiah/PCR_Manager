import React from 'react';
import { Check, RotateCcw } from 'lucide-react';
import { cn } from '../../lib/cn';
import { Button } from '../../components/ui/Button';
import {
  COULEUR_DOMAINE,
  FILTRES_STATUT,
  GROUPES_DOMAINES,
  LIBELLE_DOMAINE,
  type CategorieFiltre,
  type Domaine,
  type Filtres,
  type StatutFiltre,
} from './actionFilters';

type Variante = 'danger' | 'warn' | 'neutral' | 'accent';

const ACTIF: Record<Variante, string> = {
  danger: 'bg-dangerBg border-danger',
  warn: 'bg-warnBg border-warn',
  neutral: 'bg-neutralBg border-neutral',
  accent: 'bg-accentSoft border-accent',
};

const POINT: Record<Exclude<Variante, 'accent'>, string> = {
  danger: 'var(--danger)',
  warn: 'var(--warn)',
  neutral: 'var(--neutral)',
};

/** Pastille de couleur (décorative : le texte est toujours présent à côté). */
export function Pastille({ couleur }: { couleur: string }) {
  return (
    <span
      aria-hidden="true"
      className="inline-block w-2 h-2 rounded-full flex-shrink-0"
      style={{ backgroundColor: couleur }}
    />
  );
}

/** Pastille du domaine d'une action, reprise sur les lignes du tableau. */
export function PastilleDomaine({ domaine }: { domaine: Domaine }) {
  return <Pastille couleur={COULEUR_DOMAINE[domaine]} />;
}

interface PillProps {
  actif: boolean;
  onClick: () => void;
  count: number;
  variante: Variante;
  couleur?: string;
  fort?: boolean;
  children: React.ReactNode;
}

function Pill({ actif, onClick, count, variante, couleur, fort, children }: PillProps) {
  return (
    <button
      type="button"
      aria-pressed={actif}
      onClick={onClick}
      className={cn(
        'inline-flex items-center gap-1.5 border rounded-full px-[10px] py-[4px] text-[12.5px] whitespace-nowrap transition-colors duration-100',
        // Sans résultat : texte atténué (contraste AA conservé), jamais masqué.
        count === 0 && !actif ? 'text-textMuted' : 'text-text',
        fort || actif ? 'font-semibold' : 'font-medium',
        actif ? cn(ACTIF[variante], 'shadow-sm') : 'bg-surface border-border hover:bg-surfaceHover',
      )}
    >
      {actif && <Check size={12} strokeWidth={3} aria-hidden="true" className="flex-shrink-0" />}
      {couleur && <Pastille couleur={couleur} />}
      {children} <span className="font-mono text-[11.5px] text-textMuted tabular-nums">{count}</span>
    </button>
  );
}

interface Props {
  filtres: Filtres;
  compteStatut: Record<StatutFiltre, number>;
  compteCategorie: Record<CategorieFiltre, number>;
  nombreResultats: number;
  actifs: boolean;
  onStatut: (s: StatutFiltre) => void;
  onCategorie: (c: CategorieFiltre) => void;
  onReinitialiser: () => void;
}

export function ActionFiltersBar({ filtres, compteStatut, compteCategorie, nombreResultats, actifs, onStatut, onCategorie, onReinitialiser }: Props) {
  return (
    <div className="bg-surface border border-border rounded p-3 space-y-3 min-w-0">
      <div className="flex flex-wrap items-start gap-x-3 gap-y-1.5">
        <span id="filtre-statut-titre" className="w-[78px] flex-shrink-0 pt-[5px] text-[11.5px] font-semibold uppercase tracking-wide text-textMuted">
          Statut
        </span>
        <div role="group" aria-labelledby="filtre-statut-titre" className="flex flex-wrap items-center gap-1.5 min-w-0 flex-1">
          {FILTRES_STATUT.map((f) => (
            <Pill
              key={f.value}
              actif={filtres.statut === f.value}
              onClick={() => onStatut(f.value)}
              count={compteStatut[f.value]}
              variante={f.variant ?? 'accent'}
              couleur={f.variant ? POINT[f.variant] : undefined}
            >
              {f.label}
            </Pill>
          ))}
        </div>
      </div>

      <div className="flex flex-wrap items-start gap-x-3 gap-y-1.5">
        <span id="filtre-categorie-titre" className="w-[78px] flex-shrink-0 pt-[5px] text-[11.5px] font-semibold uppercase tracking-wide text-textMuted">
          Catégorie
        </span>
        <div role="group" aria-labelledby="filtre-categorie-titre" className="space-y-2 min-w-0 flex-1">
          <div>
            <Pill actif={filtres.categorie === 'toutes'} onClick={() => onCategorie('toutes')} count={compteCategorie.toutes} variante="accent">
              Toutes
            </Pill>
          </div>
          {GROUPES_DOMAINES.map((g) => {
            const seule = g.categories.length === 1 ? g.categories[0] : null;
            return (
              <div key={g.domaine} role="group" aria-label={LIBELLE_DOMAINE[g.domaine]} className="flex flex-wrap items-center gap-1.5 min-w-0">
                {seule ? (
                  <Pill
                    actif={filtres.categorie === seule.value}
                    onClick={() => onCategorie(seule.value)}
                    count={compteCategorie[seule.value]}
                    variante="accent"
                    couleur={COULEUR_DOMAINE[g.domaine]}
                    fort
                  >
                    {seule.label}
                  </Pill>
                ) : (
                  <>
                    <Pill
                      actif={filtres.categorie === g.domaine}
                      onClick={() => onCategorie(g.domaine)}
                      count={compteCategorie[g.domaine]}
                      variante="accent"
                      couleur={COULEUR_DOMAINE[g.domaine]}
                      fort
                    >
                      {g.label}
                    </Pill>
                    {g.categories.map((c) => (
                      <Pill
                        key={c.value}
                        actif={filtres.categorie === c.value}
                        onClick={() => onCategorie(c.value)}
                        count={compteCategorie[c.value]}
                        variante="accent"
                      >
                        {c.label}
                      </Pill>
                    ))}
                  </>
                )}
              </div>
            );
          })}
        </div>
      </div>

      <div className="flex flex-wrap items-center justify-between gap-2 border-t border-border pt-2">
        <p role="status" aria-live="polite" className="text-[12.5px] text-textMuted">
          {nombreResultats === 0 ? 'Aucune action' : nombreResultats === 1 ? '1 action' : `${nombreResultats} actions`}
        </p>
        {actifs && (
          <Button size="sm" variant="ghost" onClick={onReinitialiser}>
            <RotateCcw size={13} className="mr-1.5" aria-hidden="true" />
            Réinitialiser les filtres
          </Button>
        )}
      </div>
    </div>
  );
}
