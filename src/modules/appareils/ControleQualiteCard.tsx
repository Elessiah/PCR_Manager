// Contrôle qualité de la fiche appareil (onglet « Contrôles », lot H) : cycle courant EN CHAÎNE.
// 1ᵉʳ interne = CQ externe + 3 mois, chaque interne suivant = réalisation du précédent + 3 mois,
// CQ externe suivant = réalisation de l'interne à 9 mois + 3 mois (à défaut CQ externe + 12 mois).
// Sans aucun CQ : 1ᵉʳ CQ externe = mise en service + 12 mois. Rapport PDF par contrôle réalisé.
// Seul le cycle courant est montré ici ; les cycles clos et les contrôles détachés sont dans
// l'onglet « Historique » de la fiche (décision du 07/12/2026).
import { useCallback, useState } from 'react';
import { Calendar, Plus } from 'lucide-react';
import { Badge } from '../../components/ui/Badge';
import { Button } from '../../components/ui/Button';
import { Card, CardBody, CardHead, CardTitle } from '../../components/ui/Card';
import { formatDateFr, jourIso, todayIso } from '../../lib/dates';
import { statusFromDate } from '../../lib/status';
import { chaineCq, appareilAlertDelay, type AppareilEcheance } from '../../lib/appareilEcheances';
import { useAlertDelayConfig } from '../../lib/alertDelays';
import { dateACompleter, dateSaisie, echeancesInternesEnChaine, externeDate, interneLabel, isRealise, splitCqCycles } from '../../lib/cqCycles';
import type { Appareil, ControleQualite, Document } from '../../types/domain';
import { ControleExterneModal, ControleInterneRealisationModal } from './AppareilModals';
import { CqDateBadge, CqDateButton, cqDateEtat } from './CqDateAction';
import LienHistorique from './LienHistorique';
import CqExterneSuppression from './CqExterneSuppression';
import RapportPdf from './RapportPdf';
import StatutEcheance, { StatutBadge } from './StatutEcheance';

/** Nombre de jours entre aujourd'hui et une date ISO (négatif si passée), sans effet de fuseau horaire. */
function daysFromToday(iso: string): number {
  const toUtc = (d: string) => {
    const [y, m, j] = jourIso(d).split('-').map(Number);
    return Date.UTC(y, m - 1, j);
  };
  return Math.round((toUtc(iso) - toUtc(todayIso())) / 86_400_000);
}

function joursRestants(iso: string): string {
  const diff = daysFromToday(iso);
  if (diff < 0) return `${Math.abs(diff)} jour(s) passé(s)`;
  if (diff === 0) return "Aujourd'hui";
  if (diff === 1) return 'Demain';
  return `${diff} jour(s)`;
}

export default function ControleQualiteCard({ appareil, echeances, controles, documents }: {
  appareil: Appareil;
  echeances: AppareilEcheance[];
  /** Contrôles qualité de CET appareil. */
  controles: ControleQualite[];
  documents: Document[];
}) {
  const config = useAlertDelayConfig();
  const [showCQModal, setShowCQModal] = useState(false);
  const [cqEnSaisie, setCqEnSaisie] = useState<ControleQualite | null>(null);
  // Après la suppression d'un CQ externe, son bouton disparaît : le focus va à « Saisir CQ externe ».
  const focusSaisirExterne = useCallback(() => {
    setTimeout(() => document.getElementById('cq-saisir-externe-btn')?.focus(), 0);
  }, []);

  const cqCycles = splitCqCycles(controles);
  const externe = cqCycles.current?.externe;
  const internes = cqCycles.current?.internes ?? [];
  const chaine = chaineCq(cqCycles.current);
  const delai = appareilAlertDelay('controle_qualite', config);
  const prochainExterne = echeances.find(e => e.id === `cq_externe_suivant-${appareil.id}`);
  const neufMois = internes.length >= 3 ? internes[2] : undefined;
  const subProchain = !externe
    ? '12 mois après la mise en service (aucun contrôle qualité saisi)'
    : neufMois && dateSaisie(neufMois.date_realisation)
    ? `3 mois après le contrôle interne à 9 mois (réalisé le ${formatDateFr(dateSaisie(neufMois.date_realisation))})`
    : '12 mois après le contrôle externe, à défaut de contrôle interne à 9 mois réalisé';

  const cycleDe = (c: ControleQualite) => [cqCycles.current, ...cqCycles.history].find(cy => cy && cy.externe.id === c.controle_externe_id) ?? undefined;
  const externeDeLInterne = (c: ControleQualite) => {
    const cycle = c.type_ === 'externe' ? null : cycleDe(c);
    return cycle ? externeDate(cycle.externe) : null;
  };
  // Échéance montrée dans la modale de saisie : celle de la chaîne (comme la carte et les Actions).
  const echeanceDe = (c: ControleQualite) => (c.type_ === 'externe'
    ? jourIso(c.date_echeance)
    : echeancesInternesEnChaine(cycleDe(c)).get(c.id) ?? jourIso(c.date_echeance));
  const libelleDate = (c: ControleQualite) => { const e = cqDateEtat(c); return e === 'completer' ? 'Compléter la date' : e === 'verifier' ? 'Corriger la date' : null; };
  const rapport = (c: ControleQualite, libelle: string) => (isRealise(c)
    ? <RapportPdf entite="controle_qualite" entiteId={c.id} documents={documents} libelle={libelle} />
    : null);

  return (
    <Card className="col-span-2" role="region" aria-label="Contrôle qualité">
      <CardHead>
        <CardTitle>Contrôle qualité</CardTitle>
        <Button id="cq-saisir-externe-btn" variant="primary" size="sm" className="inline-flex items-center gap-1.5 text-[12px]" onClick={() => setShowCQModal(true)}>
          <Plus size={12} /> Saisir CQ externe
        </Button>
      </CardHead>
      <CardBody className="espace-y-3.5">
        {!externe && (
          <p className="text-[13px] text-textSoft leading-relaxed">
            {cqCycles.orphans.length > 0
              ? "Aucun cycle de contrôle qualité en cours (les contrôles détachés sont dans l'onglet « Historique »)."
              : 'Aucun contrôle qualité enregistré.'} Cliquez sur « Saisir CQ externe » et indiquez la date du dernier
            contrôle réalisé par l'organisme agréé : les contrôles internes (partiel, complet, partiel) seront
            planifiés en chaîne, chacun 3 mois après le précédent.
          </p>
        )}
        {externe && (
          <CqExterneSuppression
            key={externe.id}
            externe={externe}
            internes={internes}
            referenceSuivanteDate={cqCycles.history[0] ? externeDate(cqCycles.history[0].externe) : null}
            onDeleted={focusSaisirExterne}
          >
            {boutonSupprimer => (
              <div className="flex flex-wrap items-center gap-3.5 px-3.5 py-3 bg-accentSoft border border-accentSoftBorder rounded-lg">
                <div className="w-9 h-9 rounded bg-white border border-accentSoftBorder grid place-items-center text-accent">
                  <Calendar size={16} />
                </div>
                <div className="flex-1">
                  <div className="font-semibold text-[14px]">Contrôle qualité externe — point de départ du cycle</div>
                  <div className="text-textSoft text-[12.5px] mt-px">
                    {dateACompleter(externe)
                      ? `Contrôle externe réalisé, date non saisie (échéance le ${formatDateFr(externe.date_echeance)})`
                      : isRealise(externe)
                      ? `Dernier contrôle externe : ${formatDateFr(externe.date_realisation)}`
                      : `Contrôle externe non réalisé (ancienne saisie), échéance le ${formatDateFr(externe.date_echeance)}`}
                    {' '}· les contrôles internes sont calculés automatiquement
                  </div>
                </div>
                <Badge variant="accent" icon={null}>Référence cycle</Badge>
                <CqDateBadge controle={externe} />
                <CqDateButton controle={externe} libelle="contrôle qualité externe" onClick={setCqEnSaisie} />
                {rapport(externe, `contrôle qualité externe du ${formatDateFr(externeDate(externe))}`)}
                {boutonSupprimer}
              </div>
            )}
          </CqExterneSuppression>
        )}

        {internes.length > 0 && (
          <div className="espace-y-2">
            {internes.map((controle, idx) => {
              const realise = isRealise(controle);
              const due = chaine.internes.get(controle.id) ?? jourIso(controle.date_echeance);
              const status = echeances.find(e => e.id === `cq-${controle.id}`)?.status ?? statusFromDate(due, delai);
              const isLast = idx === internes.length - 1;
              const typeLabel = interneLabel(controle, cqCycles.current);
              const sousTitre = idx === 0 ? '3 mois après le contrôle externe' : '3 mois après le contrôle interne précédent';

              return (
                <div key={controle.id} className={`py-3 px-4 flex flex-wrap items-center gap-x-6 gap-y-2 ${isLast ? '' : 'border-b border-border'}`}>
                  <div className="flex-1">
                    <div className="font-medium text-sm">{typeLabel}</div>
                    <div className="text-xs text-textMuted mt-0.5">{sousTitre}</div>
                  </div>
                  <div className="min-w-32 text-right">
                    <div className="text-sm font-mono">{formatDateFr(due)}</div>
                    <div className="text-xs text-textMuted mt-0.5">
                      {realise
                        ? (dateSaisie(controle.date_realisation) ? `Réalisé le ${formatDateFr(dateSaisie(controle.date_realisation))}` : 'Date de réalisation non saisie')
                        : joursRestants(due)}
                    </div>
                  </div>
                  {realise ? (
                    <>
                      <Badge variant="ok">Réalisé</Badge>
                      <CqDateBadge controle={controle} />
                    </>
                  ) : (
                    <StatutBadge status={status} nonSaisi="Non saisi" fait={false} />
                  )}
                  {rapport(controle, `${typeLabel}, échéance le ${formatDateFr(due)}`)}
                  <Button
                    variant="ghost"
                    size="sm"
                    id={`cq-interne-btn-${controle.id}`}
                    onClick={() => setCqEnSaisie(controle)}
                    aria-label={`${libelleDate(controle) ?? (realise ? 'Modifier la réalisation' : 'Saisir la réalisation')} : ${typeLabel}, échéance le ${formatDateFr(due)}`}
                  >
                    {libelleDate(controle) ?? (realise ? 'Modifier' : 'Saisir la réalisation')}
                  </Button>
                </div>
              );
            })}
          </div>
        )}

        {prochainExterne && (
          <div className="border-t border-border" data-testid="cq-prochain-externe">
            <StatutEcheance
              label="Prochain contrôle qualité externe"
              sub={subProchain}
              derniereLabel="Dernier"
              derniere={externe && isRealise(externe) ? externeDate(externe) : null}
              deadline={prochainExterne.deadline}
              status={prochainExterne.status}
            />
          </div>
        )}
        {/* Décision du 07/12/2026 : cycles clos et contrôles détachés dans l'onglet « Historique »
            (où ils restent corrigeables) ; statuts et échéances calculés comme avant. */}
        <LienHistorique
          appareilId={appareil.id}
          plus={cqCycles.history.reduce((n, c) => n + 1 + c.internes.length, 0) + cqCycles.orphans.length}
          quoi="contrôle qualité"
        />
      </CardBody>

      {showCQModal && <ControleExterneModal appareilId={appareil.id} onClose={() => setShowCQModal(false)} />}
      {cqEnSaisie && (
        <ControleInterneRealisationModal
          controle={cqEnSaisie}
          libelle={cqEnSaisie.type_ === 'externe' ? 'Contrôle qualité externe' : interneLabel(cqEnSaisie, cycleDe(cqEnSaisie))}
          externeDate={externeDeLInterne(cqEnSaisie)}
          echeance={echeanceDe(cqEnSaisie)}
          onClose={() => {
            const id = cqEnSaisie.id;
            setCqEnSaisie(null);
            // Rend le focus au bouton de la ligne (la modale démonte son propre focus).
            setTimeout(() => (document.getElementById(`cq-interne-btn-${id}`) ?? document.getElementById(`cq-date-btn-${id}`) ?? document.getElementById('cq-saisir-externe-btn'))?.focus(), 0);
          }}
        />
      )}
    </Card>
  );
}
