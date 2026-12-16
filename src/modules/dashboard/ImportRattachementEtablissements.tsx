// Étape « Établissements » de l'import (décision utilisateur du 08/12/2026) : un établissement de
// la sauvegarde dont le nom ne correspond à aucun établissement de ce poste (casse et espaces
// ignorés) n'est jamais fusionné en silence. Pour chacun, l'utilisateur choisit « Fusionner dans »
// un établissement de ce poste ou « Créer une nouvelle entreprise ». Aucun choix par défaut ;
// rien n'est écrit avant la confirmation de l'import, et le Rust revalide tous les choix.
import React, { useEffect, useRef, useState } from 'react';
import { FieldError, FormError } from '../../components/ui/FormField';
import type { EtablissementARattacher, EtablissementPoste, Rattachement } from '../../types/domain';

type Choix = { action: 'fusionner' | 'creer' | null; cible: number | null; nom: string };

const norme = (v: string) => v.trim().split(/\s+/).join(' ').toLowerCase();

/** Erreurs par ligne (clé `ligne`) : choix manquant, dénomination vide ou déjà prise. */
export function erreursRattachement(
  aRattacher: readonly EtablissementARattacher[],
  poste: readonly EtablissementPoste[],
  choix: Readonly<Record<number, Choix>>,
): Record<number, string> {
  const erreurs: Record<number, string> = {};
  const pris = new Set(poste.map(p => norme(p.denomination)));
  for (const e of aRattacher) {
    const c = choix[e.ligne];
    if (!c || c.action === null) {
      erreurs[e.ligne] = 'Choisissez « Fusionner dans » ou « Créer une nouvelle entreprise ».';
    } else if (c.action === 'fusionner') {
      if (c.cible === null || !poste.some(p => p.id === c.cible)) erreurs[e.ligne] = 'Choisissez l\'établissement de ce poste.';
    } else {
      const n = norme(c.nom);
      if (n === '') erreurs[e.ligne] = 'Saisissez la dénomination de la nouvelle entreprise. Ex. Clinique du Parc.';
      else if (pris.has(n)) erreurs[e.ligne] = `Un autre établissement s'appelle déjà « ${c.nom.trim()} ». Choisissez une dénomination différente (ex. ajoutez la ville).`;
      else pris.add(n);
    }
  }
  return erreurs;
}

/** Choix envoyés au Rust (un par établissement à placer). */
export function rattachements(
  aRattacher: readonly EtablissementARattacher[],
  choix: Readonly<Record<number, Choix>>,
): Rattachement[] {
  return aRattacher.map(e => {
    const c = choix[e.ligne];
    return c.action === 'fusionner'
      ? { ligne: e.ligne, fusionnerDans: c.cible ?? undefined }
      : { ligne: e.ligne, denomination: c.nom.trim() };
  });
}

interface Props {
  aRattacher: EtablissementARattacher[];
  poste: EtablissementPoste[];
  /** Choix déjà faits (retour sur cette étape) : repris tels quels. */
  initiaux?: Rattachement[];
  loading: boolean;
  error: string;
  onConfirm: (choix: Rattachement[]) => void;
  onCancel: () => void;
}

export function ImportRattachementEtablissements({ aRattacher, poste, initiaux = [], loading, error, onConfirm, onCancel }: Props) {
  const nomPoste = (id: number | null) => poste.find(p => p.id === id)?.denomination || 'Établissement sans nom';
  const [choix, setChoix] = useState<Record<number, Choix>>(() => {
    const init: Record<number, Choix> = {};
    for (const e of aRattacher) {
      const r = initiaux.find(i => i.ligne === e.ligne);
      const suggestion = e.meme_siret ?? e.meme_nom ?? poste[0]?.id ?? null;
      init[e.ligne] = {
        action: r ? (r.fusionnerDans !== undefined ? 'fusionner' : 'creer') : null,
        cible: r?.fusionnerDans ?? suggestion,
        nom: r?.denomination ?? e.denomination,
      };
    }
    return init;
  });
  const [erreurs, setErreurs] = useState<Record<number, string>>({});
  const titreRef = useRef<HTMLHeadingElement>(null);
  useEffect(() => { titreRef.current?.focus(); }, []);

  const modifier = (ligne: number, maj: Partial<Choix>) => {
    setChoix(prev => ({ ...prev, [ligne]: { ...prev[ligne], ...maj } }));
    if (erreurs[ligne]) setErreurs(prev => { const n = { ...prev }; delete n[ligne]; return n; });
  };

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (loading) return;
    const errs = erreursRattachement(aRattacher, poste, choix);
    setErreurs(errs);
    const premiere = aRattacher.find(a => errs[a.ligne]);
    if (premiere) {
      document.getElementById(`rattachement-${premiere.ligne}-fusionner`)?.focus();
      return;
    }
    onConfirm(rattachements(aRattacher, choix));
  };

  return (
    <form noValidate onSubmit={handleSubmit} className="espace-y-4" data-testid="import-rattachement">
      <h3 ref={titreRef} tabIndex={-1} className="text-sm font-semibold outline-hidden">
        {aRattacher.length > 1 ? 'Établissements à placer' : 'Établissement à placer'}
      </h3>
      <p className="text-xs text-textSoft">
        {aRattacher.length > 1
          ? 'Ces établissements de la sauvegarde ne portent le nom d\'aucun établissement de ce poste.'
          : 'Cet établissement de la sauvegarde ne porte le nom d\'aucun établissement de ce poste.'}
        {' '}Pour chacun, choisissez de fusionner ses données dans un établissement existant ou de créer une nouvelle
        entreprise. Une fusion ne peut pas être défaite : les travailleurs et appareils ne se déplacent pas d'un
        établissement à l'autre. Rien n'est enregistré avant « Continuer l'import » (puis le choix des valeurs
        différentes, s'il y en a).
      </p>
      <FormError>{error || null}</FormError>

      {aRattacher.map(e => {
        const c = choix[e.ligne];
        const id = `rattachement-${e.ligne}`;
        const err = erreurs[e.ligne];
        return (
          <fieldset
            key={e.ligne}
            className={`border rounded-md p-3 espace-y-2 ${err ? 'border-danger' : 'border-border'}`}
            aria-describedby={err ? `${id}-erreur` : undefined}
            data-testid={id}
          >
            <legend className="px-1 text-xs font-semibold wrap-break-word">
              « {e.denomination} »{e.siret ? ` (SIRET ${e.siret})` : ''}
            </legend>
            {e.meme_siret !== null && (
              <p className="text-xs text-textMuted">Même SIRET que « {nomPoste(e.meme_siret)} » de ce poste, sous un autre nom.</p>
            )}
            {e.meme_siret === null && e.meme_nom !== null && (
              <p className="text-xs text-textMuted">Même nom que « {nomPoste(e.meme_nom)} » de ce poste, mais un autre SIRET.</p>
            )}
            <div className="espace-y-1">
              <label className="flex items-center text-xs cursor-pointer">
                <input
                  id={`${id}-fusionner`}
                  type="radio"
                  name={id}
                  className="mr-2"
                  checked={c.action === 'fusionner'}
                  disabled={loading || poste.length === 0}
                  onChange={() => modifier(e.ligne, { action: 'fusionner' })}
                />
                Fusionner dans
              </label>
              <select
                aria-label={`Établissement de ce poste où fusionner « ${e.denomination} »`}
                className="ml-5 max-w-full px-2 py-1 text-xs border border-border rounded-md disabled:opacity-50"
                value={c.cible ?? ''}
                disabled={loading || c.action !== 'fusionner'}
                onChange={ev => modifier(e.ligne, { cible: Number(ev.target.value) })}
              >
                {poste.map(p => (
                  <option key={p.id} value={p.id}>{p.denomination || 'Établissement sans nom'}</option>
                ))}
              </select>
            </div>
            <div className="espace-y-1">
              <label className="flex items-center text-xs cursor-pointer">
                <input
                  id={`${id}-creer`}
                  type="radio"
                  name={id}
                  className="mr-2"
                  checked={c.action === 'creer'}
                  disabled={loading}
                  onChange={() => modifier(e.ligne, { action: 'creer' })}
                />
                Créer une nouvelle entreprise
              </label>
              <input
                type="text"
                autoComplete="off"
                aria-label={`Dénomination de la nouvelle entreprise créée pour « ${e.denomination} »`}
                className="ml-5 w-11/12 px-2 py-1 text-xs border border-border rounded-md disabled:opacity-50"
                value={c.nom}
                disabled={loading || c.action !== 'creer'}
                onChange={ev => modifier(e.ligne, { nom: ev.target.value })}
              />
            </div>
            {err && <FieldError id={`${id}-erreur`}>{err}</FieldError>}
          </fieldset>
        );
      })}

      <button
        type="submit"
        disabled={loading}
        className="w-full px-4 py-2.5 bg-accent hover:bg-accentHover text-white text-xs font-semibold rounded-md disabled:opacity-50 disabled:cursor-not-allowed"
      >
        {loading ? 'Import en cours…' : "Continuer l'import"}
      </button>
      <button
        type="button"
        disabled={loading}
        onClick={onCancel}
        className="w-full px-4 py-2 text-xs font-semibold border border-border rounded-md hover:bg-surface2 disabled:opacity-50"
      >
        Annuler l'import
      </button>
    </form>
  );
}
