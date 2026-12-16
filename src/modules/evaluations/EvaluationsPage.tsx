// Page « Évaluations » (lot F, décision de l'utilisateur) : chaque travailleur avec la date et le
// résultat de sa dernière évaluation terminée, et le bouton « Rédiger une évaluation ». Le
// référentiel des compétences des appareils a été retiré (lot G : formation aux appareils dans
// l'onglet Habilitation et la fiche appareil).

import { useNavigate } from 'react-router';
import { useQuery } from '@tanstack/react-query';
import { Plus } from 'lucide-react';
import { api } from '../../lib/api';
import { PageHead } from '../../components/ui/PageHead';
import { Card } from '../../components/ui/Card';
import { Badge } from '../../components/ui/Badge';
import { Button } from '../../components/ui/Button';
import { Table, THead, TBody, TR, TH, TD } from '../../components/ui/Table';
import { formatDateFr } from '../../lib/dates';
import { fonctionLabel } from '../../lib/labels';
import { getErrorMessage } from '../../lib/errors';
import { resultatDerniere } from '../../lib/evaluationGrille';
import { DERNIERES_KEY } from './evaluationQueries';
import { useEtablissementId } from '../../context/EtablissementActifContext';

export default function EvaluationsPage() {
  const etablissementId = useEtablissementId();
  const navigate = useNavigate();
  const { data: travailleurs = [], isLoading, error } = useQuery({
    queryKey: ['travailleurs', etablissementId],
    queryFn: () => api.travailleur.list(etablissementId),
  });
  const { data: dernieres = [], error: erreurDernieres } = useQuery({
    queryKey: [...DERNIERES_KEY, etablissementId],
    queryFn: () => api.evaluation.dernieres(etablissementId),
  });

  const tries = [...travailleurs].sort(
    (a, b) => a.nom.localeCompare(b.nom, 'fr', { sensitivity: 'base' }) || a.prenom.localeCompare(b.prenom, 'fr', { sensitivity: 'base' }),
  );

  return (
    <div className="espace-y-8">
      <div className="espace-y-4">
        <PageHead
          title="Évaluations"
          sub="Évaluation des compétences au poste de travail : dernière évaluation de chaque travailleur"
          actions={
            <Button variant="primary" onClick={() => navigate('/evaluations/nouvelle')} className="inline-flex items-center gap-2">
              <Plus size={14} />
              Rédiger une évaluation
            </Button>
          }
        />
        <Card>
          {isLoading && <div className="p-8 text-center text-textSoft text-[14px]">Chargement…</div>}
          {error && <div className="p-8 text-center text-danger text-[14px]">{getErrorMessage(error, 'Impossible de charger les travailleurs')}</div>}
          {erreurDernieres && (
            <div role="alert" className="p-4 text-danger text-[13px]">
              {getErrorMessage(erreurDernieres, 'Impossible de charger les dernières évaluations')} Les résultats ci-dessous ne sont pas fiables.
            </div>
          )}
          {!isLoading && !error && (
            <Table aria-label="Dernière évaluation de chaque travailleur">
              <THead>
                <TR>
                  <TH>Travailleur</TH>
                  <TH>Fonction</TH>
                  <TH>Dernière évaluation</TH>
                  <TH>Résultat</TH>
                  <TH className="text-right">Actions</TH>
                </TR>
              </THead>
              <TBody>
                {tries.length === 0 && (
                  <TR>
                    <TD colSpan={5}><span className="text-textSoft text-[13px]">Aucun travailleur enregistré.</span></TD>
                  </TR>
                )}
                {tries.map((t) => {
                  const d = dernieres.find((e) => e.travailleur_id === t.id);
                  return (
                    <TR key={t.id}>
                      <TD>
                        <button
                          type="button"
                          onClick={() => navigate(`/travailleurs/${t.id}?tab=hab`)}
                          className="font-semibold text-[14px] hover:underline text-left"
                        >
                          {t.nom} {t.prenom}
                        </button>
                      </TD>
                      <TD><span className="text-[13px]">{fonctionLabel(t.fonction) ?? '—'}</span></TD>
                      <TD><span className="text-[13px] mono">{erreurDernieres ? '?' : d ? formatDateFr(d.date_evaluation) : '—'}</span></TD>
                      <TD>
                        {erreurDernieres ? (
                          <Badge variant="neutral">Indisponible</Badge>
                        ) : (
                          <Badge variant={!d ? 'neutral' : d.non_acquis.length === 0 ? 'ok' : 'warn'}>{resultatDerniere(d)}</Badge>
                        )}
                      </TD>
                      <TD className="text-right">
                        <Button
                          size="sm"
                          onClick={() => navigate(`/evaluations/nouvelle?travailleur=${t.id}`)}
                          aria-label={`Rédiger une évaluation pour ${t.prenom} ${t.nom}`}
                        >
                          Rédiger une évaluation
                        </Button>
                      </TD>
                    </TR>
                  );
                })}
              </TBody>
            </Table>
          )}
        </Card>
      </div>
    </div>
  );
}
