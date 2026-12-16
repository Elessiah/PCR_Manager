// Onglet Habilitation (lot F, décision de l'utilisateur) : résultat de la dernière évaluation
// terminée, bouton « Rédiger une évaluation » et historique (voir, modifier, supprimer avec
// confirmation, exporter en PDF ; « Brouillon » pour une grille incomplète, sans PDF).

import { Fragment, useEffect, useRef, useState } from 'react';
import { useNavigate } from 'react-router';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { FileDown, Pencil, Plus, Trash2, Eye, EyeOff } from 'lucide-react';
import { api } from '../../lib/api';
import { Badge } from '../../components/ui/Badge';
import { Button } from '../../components/ui/Button';
import { Card, CardBody, CardHead, CardTitle } from '../../components/ui/Card';
import { formatDateFr } from '../../lib/dates';
import { getErrorMessage } from '../../lib/errors';
import { COTATION_LABELS, ITEMS_GRILLE, NON_EVALUE, cotationsParCode, resultatEvaluation } from '../../lib/evaluationGrille';
import type { Evaluation, Travailleur } from '../../types/domain';
import { evaluationsKey, invalidateEvaluations } from './evaluationQueries';
import { useEvaluationPdf } from './useEvaluationPdf';

/** Dernière évaluation terminée (les brouillons ne comptent pas). */
export function derniereTerminee(evaluations: readonly Evaluation[]): Evaluation | undefined {
  return [...evaluations]
    .filter((e) => !e.brouillon)
    .sort((a, b) => b.date_evaluation.localeCompare(a.date_evaluation) || b.id - a.id)[0];
}

/** Libellé d'une ligne de l'historique. */
export function libelleHistorique(ev: Evaluation): string {
  if (ev.brouillon) {
    const n = ev.items.length;
    // Le badge « Brouillon » précède ce texte dans l'historique.
    return `${n} item${n > 1 ? 's' : ''} coté${n > 1 ? 's' : ''} sur ${ITEMS_GRILLE.length}`;
  }
  return resultatEvaluation(ev.items);
}

export function DetailEvaluation({ evaluation }: { evaluation: Evaluation }) {
  const cot = cotationsParCode(evaluation);
  return (
    <ul className="text-xs espace-y-1 py-2" aria-label={`Cotations de l'évaluation du ${formatDateFr(evaluation.date_evaluation)}`}>
      {ITEMS_GRILLE.map((i) => {
        const c = cot[i.code];
        return (
          <li key={i.code} className="flex gap-2">
            <span className={`mono w-7 shrink-0 font-semibold ${c === 'A' ? 'text-ok' : c ? 'text-warn' : 'text-textMuted'}`}>{c ?? '—'}</span>
            <span>
              {i.libelle}
              <span className="sr-only"> : {c ? COTATION_LABELS[c] : 'non coté'}</span>
            </span>
          </li>
        );
      })}
    </ul>
  );
}

export default function EvaluationHistorique({ travailleur }: { travailleur: Travailleur }) {
  const navigate = useNavigate();
  const qc = useQueryClient();
  const [ouverte, setOuverte] = useState<number | null>(null);
  const [aSupprimer, setASupprimer] = useState<number | null>(null);
  const [suppression, setSuppression] = useState(false);
  const { exporter, enCours } = useEvaluationPdf();
  // Focus : après « Annuler », retour sur le bouton « Supprimer » de la ligne ; après une
  // suppression, sur « Rédiger une évaluation » (le bouton supprimé n'existe plus).
  const focusApres = useRef<string | null>(null);
  useEffect(() => {
    if (focusApres.current) {
      document.getElementById(focusApres.current)?.focus();
      focusApres.current = null;
    }
  });

  const { data: evaluations = [], isLoading, error } = useQuery({
    queryKey: evaluationsKey(travailleur.id),
    queryFn: () => api.evaluation.listForTravailleur(travailleur.id),
  });

  const derniere = derniereTerminee(evaluations);
  const nonAcquis = derniere ? derniere.items.filter((i) => i.cotation !== 'A').length : 0;

  const supprimer = async (ev: Evaluation) => {
    if (suppression) return;
    setSuppression(true);
    try {
      await api.evaluation.delete(ev.id);
      focusApres.current = 'evaluation-rediger';
      setASupprimer(null);
      invalidateEvaluations(qc, travailleur.id);
      toast.success('Évaluation supprimée');
    } catch (err) {
      toast.error(getErrorMessage(err, "Impossible de supprimer l'évaluation"));
    } finally {
      setSuppression(false);
    }
  };

  const rediger = () => navigate(`/evaluations/nouvelle?travailleur=${travailleur.id}`);

  return (
    <Card>
      <CardHead>
        <CardTitle>Évaluation des compétences</CardTitle>
      </CardHead>
      <CardBody className="espace-y-4">
        <div className="flex flex-wrap items-center justify-between gap-3">
          <div className="text-sm">
            {derniere ? (
              <>
                <Badge variant={nonAcquis === 0 ? 'ok' : 'warn'}>{resultatEvaluation(derniere.items)}</Badge>
                <span className="text-xs text-textMuted ml-2">Dernière évaluation le {formatDateFr(derniere.date_evaluation)}</span>
              </>
            ) : (
              <Badge variant="neutral">{NON_EVALUE}</Badge>
            )}
          </div>
          <Button id="evaluation-rediger" variant="primary" size="sm" onClick={rediger} className="gap-1.5">
            <Plus size={13} /> Rédiger une évaluation
          </Button>
        </div>

        {isLoading && <div className="text-xs text-textMuted">Chargement de l'historique…</div>}
        {error && <div className="text-xs text-danger">{getErrorMessage(error, "Impossible de charger l'historique des évaluations")}</div>}
        {!isLoading && !error && evaluations.length === 0 && (
          <div className="text-xs text-textMuted">Aucune évaluation enregistrée.</div>
        )}
        {evaluations.length > 0 && (
          <table className="w-full text-xs" aria-label="Historique des évaluations">
            <thead>
              <tr className="text-left text-textMuted border-b border-border">
                <th scope="col" className="py-1.5 pr-2 font-semibold">Date</th>
                <th scope="col" className="py-1.5 pr-2 font-semibold">Résultat</th>
                <th scope="col" className="py-1.5 font-semibold text-right">Actions</th>
              </tr>
            </thead>
            <tbody>
              {evaluations.map((ev) => {
                const date = formatDateFr(ev.date_evaluation);
                return (
                  <Fragment key={ev.id}>
                    <tr className="border-b border-border align-top" data-testid={`evaluation-${ev.id}`}>
                      <td className="py-2 pr-2 mono">{date}</td>
                      <td className="py-2 pr-2">
                        {ev.brouillon && <Badge variant="neutral" className="mr-1.5">Brouillon</Badge>}
                        {libelleHistorique(ev)}
                      </td>
                      <td className="py-2">
                          <div className="flex flex-wrap gap-1 justify-end">
                            <Button
                              size="sm"
                              variant="ghost"
                              onClick={() => setOuverte(ouverte === ev.id ? null : ev.id)}
                              aria-expanded={ouverte === ev.id}
                              aria-label={`${ouverte === ev.id ? 'Masquer' : 'Voir'} l'évaluation du ${date}`}
                              className="gap-1"
                            >
                              {ouverte === ev.id ? <EyeOff size={12} /> : <Eye size={12} />} {ouverte === ev.id ? 'Masquer' : 'Voir'}
                            </Button>
                            <Button
                              size="sm"
                              variant="ghost"
                              onClick={() => navigate(`/evaluations/${ev.id}/modifier?travailleur=${travailleur.id}`)}
                              aria-label={`Modifier l'évaluation du ${date}`}
                              className="gap-1"
                            >
                              <Pencil size={12} /> Modifier
                            </Button>
                            {!ev.brouillon && (
                              <Button
                                size="sm"
                                variant="ghost"
                                disabled={enCours !== null}
                                onClick={() => exporter(ev, travailleur)}
                                aria-label={`Exporter en PDF l'évaluation du ${date}`}
                                className="gap-1"
                              >
                                <FileDown size={12} /> {enCours === ev.id ? 'Export…' : 'PDF'}
                              </Button>
                            )}
                            <Button
                              size="sm"
                              variant="dangerGhost"
                              id={`evaluation-suppr-${ev.id}`}
                              onClick={() => setASupprimer(ev.id)}
                              aria-label={`Supprimer l'évaluation du ${date}`}
                              className="gap-1"
                            >
                              <Trash2 size={12} /> Supprimer
                            </Button>
                          </div>
                      </td>
                    </tr>
                    {aSupprimer === ev.id && (
                      <tr className="border-b border-border">
                        <td colSpan={3} className="py-2">
                          <div className="flex flex-wrap gap-2 justify-end items-center" role="group" aria-label="Confirmer la suppression">
                            <span className="text-danger">Supprimer l'évaluation du {date} ?</span>
                            <Button size="sm" variant="dangerGhost" disabled={suppression} onClick={() => supprimer(ev)}>
                              {suppression ? 'Suppression…' : 'Supprimer'}
                            </Button>
                            <Button
                              size="sm"
                              variant="ghost"
                              disabled={suppression}
                              onClick={() => { focusApres.current = `evaluation-suppr-${ev.id}`; setASupprimer(null); }}
                              autoFocus
                            >
                              Annuler
                            </Button>
                          </div>
                        </td>
                      </tr>
                    )}
                    {ouverte === ev.id && (
                      <tr className="border-b border-border">
                        <td colSpan={3}>
                          <DetailEvaluation evaluation={ev} />
                        </td>
                      </tr>
                    )}
                  </Fragment>
                );
              })}
            </tbody>
          </table>
        )}
      </CardBody>
    </Card>
  );
}
