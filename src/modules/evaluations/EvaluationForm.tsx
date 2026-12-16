// Rédaction / modification d'une évaluation des compétences (lot F, F1/F2) : travailleur
// (choisi, ou présélectionné depuis sa fiche), date (aujourd'hui par défaut, modifiable,
// JJ/MM/AAAA), grille fixe de 14 items cotés A / E / N / NV. Une grille incomplète ne peut être
// enregistrée qu'en brouillon (décision de l'utilisateur) ; une seule évaluation par travailleur
// et par date (le backend refuse un doublon avec un message explicite).

import React, { useEffect, useMemo, useState } from 'react';
import { useNavigate, useParams, useSearchParams } from 'react-router';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { api } from '../../lib/api';
import { PageHead } from '../../components/ui/PageHead';
import { Card, CardBody } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { DateInput, FormError, FormField, Select } from '../../components/ui';
import { todayIso, validateDate } from '../../lib/dates';
import { getErrorMessage } from '../../lib/errors';
import { fonctionLabel } from '../../lib/labels';
import { COTATIONS, COTATION_LABELS, ITEMS_GRILLE, SECTIONS, cotationsParCode } from '../../lib/evaluationGrille';
import type { Cotation, CotationSaisie } from '../../types/domain';
import { evaluationsKey, invalidateEvaluations } from './evaluationQueries';
import { useEtablissementId } from '../../context/EtablissementActifContext';

/** Items non cotés (codes), dans l'ordre de la grille. */
export function itemsManquants(cotations: Readonly<Record<string, Cotation | undefined>>): string[] {
  return ITEMS_GRILLE.filter((i) => !cotations[i.code]).map((i) => i.code);
}

/** Saisie envoyée au backend : items cotés seulement, dans l'ordre de la grille. */
export function saisieCotations(cotations: Readonly<Record<string, Cotation | undefined>>): CotationSaisie[] {
  return ITEMS_GRILLE.flatMap((i) => {
    const c = cotations[i.code];
    return c ? [{ code: i.code, cotation: c }] : [];
  });
}

/** Message affiché quand on enregistre une grille incomplète comme évaluation terminée. */
export function messageIncomplet(n: number): string {
  return `Cotez tous les items de la grille avant d'enregistrer (${n} item${n > 1 ? 's' : ''} sans cotation), ou enregistrez l'évaluation en brouillon.`;
}

export default function EvaluationForm() {
  const etablissementId = useEtablissementId();
  const navigate = useNavigate();
  const qc = useQueryClient();
  const params = useParams();
  const [searchParams] = useSearchParams();
  const evaluationId = params.id ? Number(params.id) : null;
  const travailleurParam = Number(searchParams.get('travailleur')) || null;

  const [travailleurId, setTravailleurId] = useState<number | null>(travailleurParam);
  const [date, setDate] = useState(todayIso());
  const [cotations, setCotations] = useState<Record<string, Cotation | undefined>>({});
  const [tente, setTente] = useState(false);
  const [grilleTentee, setGrilleTentee] = useState(false);
  const [erreur, setErreur] = useState<string | null>(null);
  const [envoi, setEnvoi] = useState(false);
  const [chargee, setChargee] = useState(evaluationId === null);
  const [confirmerAnnuler, setConfirmerAnnuler] = useState(false);
  const [modifie, setModifie] = useState(false);

  const { data: travailleurs = [], isSuccess: travailleursCharges } = useQuery({
    queryKey: ['travailleurs', etablissementId],
    queryFn: () => api.travailleur.list(etablissementId),
  });

  // Modification : l'évaluation est lue dans l'historique du travailleur.
  const { data: historique, isError: erreurHistorique } = useQuery({
    queryKey: evaluationsKey(travailleurParam ?? 0),
    queryFn: () => api.evaluation.listForTravailleur(travailleurParam ?? 0),
    enabled: evaluationId !== null && travailleurParam !== null,
  });
  const existante = useMemo(
    () => (evaluationId === null ? undefined : historique?.find((e) => e.id === evaluationId)),
    [historique, evaluationId],
  );
  useEffect(() => {
    if (!existante || chargee) return;
    setDate(existante.date_evaluation);
    setCotations(cotationsParCode(existante));
    setChargee(true);
  }, [existante, chargee]);

  const travailleur = travailleurs.find((t) => t.id === travailleurId);
  const dateErreur = validateDate(date, { label: "La date de l'évaluation", required: true, notFuture: true });
  const manquants = itemsManquants(cotations);
  // Lot T : seul un travailleur de l'établissement actif peut être évalué (un id d'un autre
  // établissement, ou disparu, venu de l'adresse n'est jamais envoyé).
  const travailleurErreur = !travailleur ? 'Choisissez le travailleur évalué.' : null;
  const travailleurHorsEtablissement =
    travailleursCharges && travailleurParam !== null && !travailleurs.some((t) => t.id === travailleurParam);

  const retour = (tid: number | null) =>
    navigate(tid ? `/travailleurs/${tid}?tab=hab` : '/evaluations');

  const annuler = () => {
    if (modifie && !confirmerAnnuler) {
      setConfirmerAnnuler(true);
      return;
    }
    retour(travailleurId ?? travailleurParam);
  };

  const enregistrer = async (brouillon: boolean, e?: React.FormEvent) => {
    e?.preventDefault();
    if (envoi) return;
    setTente(true);
    setErreur(null);
    if (travailleurErreur || dateErreur) {
      document.getElementById(travailleurErreur ? 'evaluation-travailleur' : 'evaluation-date')?.focus();
      return;
    }
    if (!brouillon && manquants.length > 0) {
      setGrilleTentee(true);
      setErreur(messageIncomplet(manquants.length));
      document.querySelector<HTMLInputElement>(`input[name="cotation-${manquants[0]}"]`)?.focus();
      return;
    }
    setEnvoi(true);
    try {
      const items = saisieCotations(cotations);
      if (evaluationId !== null) {
        await api.evaluation.update({ id: evaluationId, dateEvaluation: date, items, brouillon });
      } else {
        await api.evaluation.create({ travailleurId: travailleurId!, dateEvaluation: date, items, brouillon });
      }
      invalidateEvaluations(qc, travailleurId!);
      toast.success(brouillon ? 'Brouillon enregistré' : 'Évaluation enregistrée');
      retour(travailleurId);
    } catch (err) {
      setErreur(getErrorMessage(err, "Impossible d'enregistrer l'évaluation"));
    } finally {
      setEnvoi(false);
    }
  };

  if (evaluationId !== null && (travailleurParam === null || travailleurHorsEtablissement || erreurHistorique || (historique && !existante))) {
    return (
      <div className="espace-y-4">
        <PageHead title="Évaluation introuvable" />
        <p className="text-sm text-textMuted">Cette évaluation n'existe plus. Revenez à la fiche du travailleur pour consulter son historique.</p>
        <Button onClick={() => retour(travailleurParam)}>Retour</Button>
      </div>
    );
  }
  if (!chargee) {
    return <div className="text-sm text-textMuted">Chargement de l'évaluation…</div>;
  }

  const coter = (code: string, c: Cotation) => { setModifie(true); setConfirmerAnnuler(false); setCotations((prev) => ({ ...prev, [code]: c })); };
  const titre = evaluationId !== null ? "Modifier l'évaluation" : 'Rédiger une évaluation';

  return (
    <div className="espace-y-4">
      <PageHead
        title={titre}
        sub={travailleur
          ? `${travailleur.prenom} ${travailleur.nom}${fonctionLabel(travailleur.fonction) ? ` · ${fonctionLabel(travailleur.fonction)}` : ''}`
          : 'Évaluation des compétences au poste de travail'}
      />
      <form noValidate onSubmit={(e) => enregistrer(false, e)} className="espace-y-4">
        <Card>
          <CardBody className="grid grid-cols-1 md:grid-cols-2 gap-4">
            <FormField label="Travailleur" required error={tente ? travailleurErreur : null}>
              <Select
                id="evaluation-travailleur"
                value={travailleurId ?? ''}
                disabled={evaluationId !== null || (travailleurParam !== null && travailleurs.some((t) => t.id === travailleurParam))}
                onChange={(e) => { setModifie(true); setTravailleurId(Number(e.target.value) || null); }}
              >
                <option value="">Choisir un travailleur…</option>
                {[...travailleurs]
                  .sort((a, b) => a.nom.localeCompare(b.nom, 'fr', { sensitivity: 'base' }) || a.prenom.localeCompare(b.prenom, 'fr', { sensitivity: 'base' }))
                  .map((t) => (
                    <option key={t.id} value={t.id}>{t.nom} {t.prenom}</option>
                  ))}
              </Select>
            </FormField>
            <FormField
              label="Date de l'évaluation"
              required
              hint="JJ/MM/AAAA, ex. 15/03/2026 (aujourd'hui par défaut)."
              error={tente ? dateErreur : null}
            >
              <DateInput id="evaluation-date" value={date} onChange={(v) => { setModifie(true); setDate(v); }} max={todayIso()} />
            </FormField>
          </CardBody>
        </Card>

        <Card>
          <CardBody>
            <p className="text-xs text-textMuted mb-3">
              Cotation : {COTATIONS.map((c) => `${c} : ${COTATION_LABELS[c]}`).join(' · ')}.
              {' '}{manquants.length === 0 ? 'Tous les items sont cotés.' : `${manquants.length} item${manquants.length > 1 ? 's' : ''} sans cotation.`}
            </p>
            <table className="w-full text-sm">
              <thead>
                <tr className="text-left text-textMuted border-b border-border">
                  <th scope="col" className="py-2 pr-2 font-semibold">Item</th>
                  {COTATIONS.map((c) => (
                    <th key={c} scope="col" className="py-2 w-14 text-center font-semibold" title={COTATION_LABELS[c]}>{c}</th>
                  ))}
                </tr>
              </thead>
              {SECTIONS.map((section) => (
                <tbody key={section}>
                  <tr>
                    <th scope="rowgroup" colSpan={COTATIONS.length + 1} className="pt-4 pb-1.5 text-left text-xs font-semibold uppercase tracking-wide text-textMuted">
                      {section}
                    </th>
                  </tr>
                  {ITEMS_GRILLE.filter((i) => i.section === section).map((i) => {
                    const manque = grilleTentee && !cotations[i.code];
                    return (
                      <tr key={i.code} className={`border-b border-border ${manque ? 'bg-warnBg' : ''}`} data-item={i.code}>
                        <th scope="row" className="py-2 pr-2 text-left font-normal" id={`item-${i.code}`}>{i.libelle}</th>
                        {COTATIONS.map((c) => (
                          <td key={c} className="py-2 text-center">
                            <input
                              type="radio"
                              name={`cotation-${i.code}`}
                              value={c}
                              checked={cotations[i.code] === c}
                              onChange={() => coter(i.code, c)}
                              aria-label={COTATION_LABELS[c]}
                              aria-describedby={`item-${i.code}`}
                              className="w-4 h-4 accent-accent cursor-pointer"
                            />
                          </td>
                        ))}
                      </tr>
                    );
                  })}
                </tbody>
              ))}
            </table>
          </CardBody>
        </Card>

        <FormError>{erreur}</FormError>
        <div className="flex flex-wrap gap-2 justify-end">
          {confirmerAnnuler && (
            <span role="alert" className="self-center text-sm text-danger">
              Abandonner la saisie ? Les cotations non enregistrées seront perdues.
            </span>
          )}
          <Button type="button" variant="ghost" onClick={annuler} disabled={envoi}>
            {confirmerAnnuler ? 'Abandonner la saisie' : 'Annuler'}
          </Button>
          <Button type="button" onClick={() => enregistrer(true)} disabled={envoi}>
            Enregistrer en brouillon
          </Button>
          <Button type="submit" variant="primary" disabled={envoi}>
            {envoi ? 'Enregistrement…' : "Enregistrer l'évaluation"}
          </Button>
        </div>
      </form>
    </div>
  );
}
