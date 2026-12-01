// Étape « conflits » de l'import : l'établissement de la sauvegarde diffère de celui de ce poste.
// Pour chaque champ différent, l'utilisateur garde la valeur actuelle (par défaut) ou prend la
// valeur importée, comme une résolution de conflit git. Rien n'est écrit avant la confirmation.
// Les valeurs importées invalides (validateurs de la fiche) ne sont jamais proposées par le Rust.
import React, { useState } from 'react';
import { FormError } from '../../components/ui/FormField';
import { isoToFr } from '../../lib/dates';
import type {
  ChampConflitEtablissement,
  ChoixEtablissement,
  ConflitEtablissement,
} from '../../types/domain';

const cle = (etablissementId: number, champ: string) => `${etablissementId}:${champ}`;

/**
 * Clés à basculer ensemble : le numéro d'enregistrement et son échéance, l'envoi et l'échéance
 * IRSN se choisissent en bloc (jamais un numéro avec l'échéance d'un autre).
 */
export function clesLiees(conflit: ConflitEtablissement, champ: ChampConflitEtablissement): string[] {
  const champs = champ.groupe ? conflit.champs.filter(c => c.groupe === champ.groupe) : [champ];
  return champs.map(c => cle(conflit.etablissement_id, c.champ));
}

/** Choix envoyés au backend : champs où la valeur importée est retenue, et différences
 *  affichées (l'import est refusé si l'établissement a changé depuis l'analyse). */
export function choixEtablissement(
  conflits: ConflitEtablissement[],
  importes: ReadonlySet<string>,
): ChoixEtablissement[] {
  return conflits.map(c => ({
    etablissementId: c.etablissement_id,
    champsImportes: c.champs.filter(ch => importes.has(cle(c.etablissement_id, ch.champ))).map(ch => ch.champ),
    conflitsVus: c.champs.map(ch => ({ champ: ch.champ, valeurActuelle: ch.valeur_actuelle, valeurImportee: ch.valeur_importee })),
  }));
}

function Valeur({ champ, valeur }: { champ: ChampConflitEtablissement; valeur: string | null }) {
  if (valeur === null) return <span className="italic text-textMuted">(vide)</span>;
  return <span className="break-words">{champ.est_date ? isoToFr(valeur) : valeur}</span>;
}

interface Props {
  conflits: ConflitEtablissement[];
  loading: boolean;
  error: string;
  onConfirm: (choix: ChoixEtablissement[]) => void;
  onCancel: () => void;
}

export function ImportConflitsEtablissement({ conflits, loading, error, onConfirm, onCancel }: Props) {
  // Clés `${id}:${champ}` des champs où la valeur importée est retenue (par défaut : aucun).
  const [importes, setImportes] = useState<Set<string>>(() => new Set());

  const choisir = (cles: string[], importer: boolean) => {
    setImportes(prev => {
      const next = new Set(prev);
      for (const k of cles) {
        if (importer) next.add(k);
        else next.delete(k);
      }
      return next;
    });
  };

  const toutImporter = () => {
    setImportes(new Set(conflits.flatMap(c => c.champs.map(ch => cle(c.etablissement_id, ch.champ)))));
  };

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (loading) return;
    onConfirm(choixEtablissement(conflits, importes));
  };

  const btnSecondaire = 'px-3 py-1.5 text-xs font-semibold border border-border rounded-md hover:bg-surface2 disabled:opacity-50';

  return (
    <form noValidate onSubmit={handleSubmit} className="space-y-4" data-testid="import-conflits">
      <h3 className="text-sm font-semibold">Établissement : valeurs différentes</h3>
      <p className="text-xs text-textSoft">
        La sauvegarde contient des informations différentes de celles de ce poste. Pour chaque champ, choisissez
        la valeur à garder (par défaut : la valeur actuelle). Le numéro d'enregistrement et sa date d'échéance,
        comme les dates de l'inventaire IRSN, se choisissent ensemble. Les champs vides sur ce poste sont complétés
        automatiquement et les documents joints ne sont pas modifiés. Rien n'est enregistré avant
        « Confirmer l'import ».
      </p>
      <FormError>{error || null}</FormError>

      <div className="flex flex-wrap gap-2">
        <button type="button" className={btnSecondaire} disabled={loading} onClick={() => setImportes(new Set())}>
          Tout garder
        </button>
        <button type="button" className={btnSecondaire} disabled={loading} onClick={toutImporter}>
          Tout importer
        </button>
      </div>

      {conflits.map(c => (
        <fieldset key={c.etablissement_id} className="border border-border rounded-md p-3">
          <legend className="px-1 text-xs font-semibold">Établissement « {c.denomination} »</legend>
          <div className="overflow-x-auto">
            <table className="w-full text-xs">
              <thead>
                <tr className="text-left text-textMuted">
                  <th scope="col" className="py-1 pr-2 font-semibold">Champ</th>
                  <th scope="col" className="py-1 pr-2 font-semibold">Valeur actuelle</th>
                  <th scope="col" className="py-1 font-semibold">Valeur importée</th>
                </tr>
              </thead>
              <tbody>
                {c.champs.map(ch => {
                  const k = cle(c.etablissement_id, ch.champ);
                  const liees = clesLiees(c, ch);
                  const importe = importes.has(k);
                  return (
                    <tr key={k} className="border-t border-border align-top" data-champ={ch.champ}>
                      <th scope="row" className="py-2 pr-2 text-left font-medium">{ch.libelle}</th>
                      <td className="py-2 pr-2">
                        <label className="flex items-start gap-1.5 cursor-pointer">
                          <input
                            type="radio"
                            name={k}
                            checked={!importe}
                            disabled={loading}
                            onChange={() => choisir(liees, false)}
                            aria-label={`${ch.libelle} : garder la valeur actuelle`}
                            className="mt-0.5"
                          />
                          <Valeur champ={ch} valeur={ch.valeur_actuelle} />
                        </label>
                      </td>
                      <td className="py-2">
                        <label className="flex items-start gap-1.5 cursor-pointer">
                          <input
                            type="radio"
                            name={k}
                            checked={importe}
                            disabled={loading}
                            onChange={() => choisir(liees, true)}
                            aria-label={`${ch.libelle} : prendre la valeur importée`}
                            className="mt-0.5"
                          />
                          <Valeur champ={ch} valeur={ch.valeur_importee} />
                        </label>
                      </td>
                    </tr>
                  );
                })}
              </tbody>
            </table>
          </div>
        </fieldset>
      ))}

      <button
        type="submit"
        disabled={loading}
        className="w-full px-4 py-2.5 bg-accent hover:bg-accentDark text-white text-xs font-semibold rounded-md disabled:opacity-50 disabled:cursor-not-allowed"
      >
        {loading ? 'Import en cours…' : 'Confirmer l\'import'}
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
