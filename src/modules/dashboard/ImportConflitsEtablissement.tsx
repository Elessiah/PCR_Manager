// Étape « conflits » de l'import : l'établissement de la sauvegarde diffère de celui de ce poste.
// Pour chaque champ différent, l'utilisateur garde la valeur actuelle (par défaut) ou prend la
// valeur importée, comme une résolution de conflit git. Rien n'est écrit avant la confirmation.
// Les valeurs importées invalides (validateurs de la fiche) ne sont jamais proposées par le Rust.
// Même étape pour les délais d'alerte par défaut (H11) et les évaluations des compétences d'un
// même travailleur à la même date dont les cotations diffèrent (lot F), et les formations aux
// appareils dont la date diffère (lot G), et les pannes, maintenances préventives et grilles de
// vérification technique interne d'un même appareil à la même date (lot H) — décisions de l'utilisateur.
import React, { useEffect, useRef, useState } from 'react';
import { FormError } from '../../components/ui/FormField';
import { formatDateFr } from '../../lib/dates';
import type {
  ChampConflitEtablissement,
  ChoixDelais,
  ChoixEtablissement,
  ChoixEvaluations,
  ChoixFormations,
  ChoixMaintenances,
  ConflitDelai,
  ConflitEtablissement,
  ConflitEvaluation,
  ConflitFormation,
  ConflitMaintenance,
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

/** Choix des délais : clés retenues et différences affichées (refus si modifiées depuis). */
export function choixDelais(conflits: readonly ConflitDelai[], importes: ReadonlySet<string>): ChoixDelais {
  return {
    delaisImportes: conflits.filter(c => importes.has(c.cle)).map(c => c.cle),
    delaisVus: conflits.map(c => ({ cle: c.cle, valeurActuelle: c.valeur_actuelle, valeurImportee: c.valeur_importee })),
  };
}

/** Choix des évaluations : clés retenues et différences affichées (refus si modifiées depuis). */
export function choixEvaluations(conflits: readonly ConflitEvaluation[], importes: ReadonlySet<string>): ChoixEvaluations {
  return {
    evaluationsImportees: conflits.filter(c => importes.has(c.cle)).map(c => c.cle),
    evaluationsVues: conflits.map(c => ({ cle: c.cle, empreinteActuelle: c.empreinte_actuelle, empreinteImportee: c.empreinte_importee })),
  };
}

/** Choix des formations aux appareils : clés retenues et différences affichées (refus si
 *  modifiées depuis). */
export function choixFormations(conflits: readonly ConflitFormation[], importes: ReadonlySet<string>): ChoixFormations {
  return {
    formationsImportees: conflits.filter(c => importes.has(c.cle)).map(c => c.cle),
    formationsVues: conflits.map(c => ({ cle: c.cle, dateActuelle: c.date_actuelle, dateImportee: c.date_importee })),
  };
}

/** Choix des pannes, préventives et grilles de VT interne : clés retenues et différences affichées
 *  (refus si modifiées depuis). */
export function choixMaintenances(conflits: readonly ConflitMaintenance[], importes: ReadonlySet<string>): ChoixMaintenances {
  return {
    maintenancesImportees: conflits.filter(c => importes.has(c.cle)).map(c => c.cle),
    maintenancesVues: conflits.map(c => ({ cle: c.cle, actuel: c.actuel, importe: c.importe })),
  };
}

/** Texte d'un délai d'alerte : « n mois » ou « délai par défaut ». */
export function texteDelai(valeur: number | null): string {
  return valeur === null ? 'délai par défaut' : `${valeur} mois`;
}

/** Ligne de conflit simple (délai, évaluation, formation) : libellé et deux textes à choisir. */
interface LigneSimple {
  cle: string;
  libelle: string;
  actuel: string;
  importe: string;
}

function TableSimple({ titre, lignes, importes, loading, choisir }: {
  titre: string;
  lignes: LigneSimple[];
  importes: ReadonlySet<string>;
  loading: boolean;
  choisir: (cles: string[], importer: boolean) => void;
}) {
  return (
    <fieldset className="border border-border rounded-md p-3">
      <legend className="px-1 text-xs font-semibold">{titre}</legend>
      <div className="overflow-x-auto">
        <table className="w-full text-xs">
          <thead>
            <tr className="text-left text-textMuted">
              <th scope="col" className="py-1 pr-2 font-semibold">Élément</th>
              <th scope="col" className="py-1 pr-2 font-semibold">Valeur actuelle</th>
              <th scope="col" className="py-1 font-semibold">Valeur importée</th>
            </tr>
          </thead>
          <tbody>
            {lignes.map(l => {
              const importe = importes.has(l.cle);
              return (
                <tr key={l.cle} className="border-t border-border align-top" data-cle={l.cle}>
                  <th scope="row" className="py-2 pr-2 text-left font-medium">{l.libelle}</th>
                  <td className="py-2 pr-2">
                    <label className="flex items-start gap-1.5 cursor-pointer">
                      <input
                        type="radio"
                        name={l.cle}
                        checked={!importe}
                        disabled={loading}
                        onChange={() => choisir([l.cle], false)}
                        aria-label={`${l.libelle} : garder la valeur actuelle, ${l.actuel}`}
                        className="mt-0.5"
                      />
                      <span className="wrap-break-word">{l.actuel}</span>
                    </label>
                  </td>
                  <td className="py-2">
                    <label className="flex items-start gap-1.5 cursor-pointer">
                      <input
                        type="radio"
                        name={l.cle}
                        checked={importe}
                        disabled={loading}
                        onChange={() => choisir([l.cle], true)}
                        aria-label={`${l.libelle} : prendre la valeur importée, ${l.importe}`}
                        className="mt-0.5"
                      />
                      <span className="wrap-break-word">{l.importe}</span>
                    </label>
                  </td>
                </tr>
              );
            })}
          </tbody>
        </table>
      </div>
    </fieldset>
  );
}

/** Texte affiché (et annoncé) d'une valeur. */
function texteValeur(champ: ChampConflitEtablissement, valeur: string | null): string {
  if (valeur === null) return '(vide)';
  return champ.est_date ? formatDateFr(valeur, '') : valeur;
}

/** Valeur importée vide alors qu'une valeur locale existe : la retenir l'efface. */
function efface(champ: ChampConflitEtablissement): boolean {
  return champ.valeur_importee === null && champ.valeur_actuelle !== null;
}

const SUFFIXE_EFFACE = ' : la valeur actuelle serait effacée';

/** Nom accessible d'un choix : contient le texte visible (valeur) pour comparer actuelle et importée. */
function nomChoix(champ: ChampConflitEtablissement, importer: boolean): string {
  if (!importer) return `${champ.libelle} : garder la valeur actuelle, ${texteValeur(champ, champ.valeur_actuelle)}`;
  return `${champ.libelle} : prendre la valeur importée, ${texteValeur(champ, champ.valeur_importee)}${efface(champ) ? SUFFIXE_EFFACE : ''}`;
}

function Valeur({ champ, valeur, avertir }: { champ: ChampConflitEtablissement; valeur: string | null; avertir?: boolean }) {
  if (valeur === null) {
    return <span className="italic text-textMuted">(vide){avertir ? SUFFIXE_EFFACE : ''}</span>;
  }
  return <span className="wrap-break-word">{texteValeur(champ, valeur)}</span>;
}

interface Props {
  conflits: ConflitEtablissement[];
  conflitsDelais?: ConflitDelai[];
  conflitsEvaluations?: ConflitEvaluation[];
  conflitsFormations?: ConflitFormation[];
  conflitsMaintenances?: ConflitMaintenance[];
  loading: boolean;
  error: string;
  onConfirm: (choix: ChoixEtablissement[], delais: ChoixDelais, evaluations: ChoixEvaluations, formations: ChoixFormations, maintenances: ChoixMaintenances) => void;
  onCancel: () => void;
}

export function ImportConflitsEtablissement({
  conflits,
  conflitsDelais = [],
  conflitsEvaluations = [],
  conflitsFormations = [],
  conflitsMaintenances = [],
  loading,
  error,
  onConfirm,
  onCancel,
}: Props) {
  // Clés `${id}:${champ}` des champs où la valeur importée est retenue (par défaut : aucun).
  const [importes, setImportes] = useState<Set<string>>(() => new Set());
  // Le focus passe sur le titre de l'étape à son affichage (le bouton précédent a disparu).
  const titreRef = useRef<HTMLHeadingElement>(null);
  useEffect(() => { titreRef.current?.focus(); }, []);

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
    setImportes(new Set([
      ...conflits.flatMap(c => c.champs.map(ch => cle(c.etablissement_id, ch.champ))),
      ...conflitsDelais.map(c => c.cle),
      ...conflitsEvaluations.map(c => c.cle),
      ...conflitsFormations.map(c => c.cle),
      ...conflitsMaintenances.map(c => c.cle),
    ]));
  };

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (loading) return;
    onConfirm(
      choixEtablissement(conflits, importes),
      choixDelais(conflitsDelais, importes),
      choixEvaluations(conflitsEvaluations, importes),
      choixFormations(conflitsFormations, importes),
      choixMaintenances(conflitsMaintenances, importes),
    );
  };

  const lignesDelais: LigneSimple[] = conflitsDelais.map(c => ({
    cle: c.cle,
    libelle: `Délai d'alerte par défaut : ${c.libelle}`,
    actuel: texteDelai(c.valeur_actuelle),
    importe: texteDelai(c.valeur_importee),
  }));
  const lignesEvaluations: LigneSimple[] = conflitsEvaluations.map(c => ({
    cle: c.cle,
    libelle: `${c.travailleur} — ${formatDateFr(c.date_evaluation)}`,
    actuel: c.resume_actuel,
    importe: c.resume_importe,
  }));
  const lignesFormations: LigneSimple[] = conflitsFormations.map(c => ({
    cle: c.cle,
    libelle: `${c.travailleur} — ${c.appareil}`,
    actuel: `Formé le ${formatDateFr(c.date_actuelle)}`,
    importe: `Formé le ${formatDateFr(c.date_importee)}`,
  }));

  const lignesMaintenances: LigneSimple[] = conflitsMaintenances.map(c => ({
    cle: c.cle,
    libelle: `${c.appareil} — ${c.libelle}`,
    actuel: c.actuel,
    importe: c.importe,
  }));

  const btnSecondaire = 'px-3 py-1.5 text-xs font-semibold border border-border rounded-md hover:bg-surface2 disabled:opacity-50';

  return (
    <form noValidate onSubmit={handleSubmit} className="espace-y-4" data-testid="import-conflits">
      <h3 ref={titreRef} tabIndex={-1} className="text-sm font-semibold outline-hidden">
        {conflits.length > 0 ? 'Établissement : valeurs différentes' : 'Valeurs différentes'}
      </h3>
      {conflits.length > 0 ? (
        <p className="text-xs text-textSoft">
          La sauvegarde contient des informations différentes de celles de ce poste. Pour chaque champ, choisissez
          la valeur à garder (par défaut : la valeur actuelle). Le numéro d'enregistrement et sa date d'échéance,
          comme les dates de l'inventaire IRSN, se choisissent ensemble. Les champs vides sur ce poste sont complétés
          automatiquement et les documents joints ne sont pas modifiés. Rien n'est enregistré avant
          « Confirmer l'import ».
        </p>
      ) : (
        <p className="text-xs text-textSoft">
          La sauvegarde contient des informations différentes de celles de ce poste. Pour chaque élément, choisissez
          la valeur à garder (par défaut : la valeur actuelle). Rien n'est enregistré avant « Confirmer l'import ».
        </p>
      )}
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
                            aria-label={nomChoix(ch, false)}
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
                            aria-label={nomChoix(ch, true)}
                            className="mt-0.5"
                          />
                          <Valeur champ={ch} valeur={ch.valeur_importee} avertir={efface(ch)} />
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

      {lignesDelais.length > 0 && (
        <TableSimple titre="Délais d'alerte" lignes={lignesDelais} importes={importes} loading={loading} choisir={choisir} />
      )}
      {lignesEvaluations.length > 0 && (
        <TableSimple titre="Évaluations des compétences" lignes={lignesEvaluations} importes={importes} loading={loading} choisir={choisir} />
      )}
      {lignesFormations.length > 0 && (
        <TableSimple titre="Formations aux appareils" lignes={lignesFormations} importes={importes} loading={loading} choisir={choisir} />
      )}
      {lignesMaintenances.length > 0 && (
        <TableSimple titre="Maintenances et vérifications techniques internes" lignes={lignesMaintenances} importes={importes} loading={loading} choisir={choisir} />
      )}

      <button
        type="submit"
        disabled={loading}
        className="w-full px-4 py-2.5 bg-accent hover:bg-accentHover text-white text-xs font-semibold rounded-md disabled:opacity-50 disabled:cursor-not-allowed"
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
