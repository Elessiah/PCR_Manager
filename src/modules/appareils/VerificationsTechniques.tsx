// Vérifications techniques de la fiche appareil (onglet « Contrôles », lot H) :
//  - interne : grille (8 items C / NC / AR, export PDF) OU saisie simple (date + rapport PDF) ;
//    éléments « À réaliser » ouverts de la dernière VT interne, « Marquer comme fait » ;
//  - externe : saisie simple (date + rapport PDF).
// Échéance : dernière + 1 an / 3 ans ; sans vérification, mise en service + 1 an / 3 ans.
import { useState } from 'react';
import { ClipboardList, FileDown, Pencil, Plus } from 'lucide-react';
import { api } from '../../lib/api';
import { Button } from '../../components/ui/Button';
import { Card, CardBody, CardHead, CardTitle } from '../../components/ui/Card';
import { formatDateFr, jourIso } from '../../lib/dates';
import { resumeGrille, vtItemLibelle } from '../../lib/vtInterne';
import { derniereVerification, type AppareilEcheance } from '../../lib/appareilEcheances';
import type { Appareil, Document, VerificationTechnique, VtInterneGrille } from '../../types/domain';
import { VerificationFormModal } from './AppareilModals';
import { VtGrilleModal } from './VtGrilleModal';
import { ArFaitModal } from './ArFaitModal';
import RapportPdf, { rapportDe } from './RapportPdf';
import SuppressionLigne, { consequenceRapport } from './SuppressionLigne';
import StatutEcheance, { StatutBadge } from './StatutEcheance';
import { useVtInternePdf } from './useVtInternePdf';
import LienHistorique from './LienHistorique';
import { verificationPeriodLabel, verificationTypeLabel } from './labels';

type TypeVt = 'annuelle_interne' | 'triennale_externe';

/** Ligne d'une vérification (carte de la fiche et onglet « Historique ») : modifier, supprimer,
 *  rapport PDF ou export de la grille. */
export function LigneVerification({ appareil, verification, grille, documents, exporter, exportEnCours, onModifier, derniere, titre }: {
  appareil: Appareil;
  /** Onglet « Historique » : type de la ligne, affiché au-dessus (listes mêlant les types). */
  titre?: string;
  /** Cette vérification est la dernière de son type : ses éléments « À réaliser » restent ouverts. */
  derniere: boolean;
  verification: VerificationTechnique;
  grille: VtInterneGrille | undefined;
  documents: Document[];
  exporter: (g: VtInterneGrille, a: Appareil) => void;
  exportEnCours: number | null;
  onModifier: () => void;
}) {
  const date = formatDateFr(jourIso(verification.date_realisation));
  const libelle = `${verificationTypeLabel(verification.type_).toLowerCase()} du ${date}`;
  const rapport = rapportDe(documents, 'verification', verification.id);
  const consequences = [
    ...(grille ? ['Sa grille et ses éléments « À réaliser » seront aussi supprimés.'] : []),
    ...consequenceRapport(Boolean(rapport)),
  ];
  return (
    <li className="py-2.5 flex flex-wrap items-center gap-x-4 gap-y-1.5" data-verification={verification.id}>
      <div className="font-mono text-[13px] w-24">{date}</div>
      <div className="flex-1 min-w-48">
        {titre && <div className="text-[12px] text-textMuted">{titre}</div>}
        <div className="text-[13px] font-medium">
          {grille ? 'Grille' : 'Saisie simple'}
          {grille && <span className="font-normal text-textSoft"> · {resumeGrille(grille)}</span>}
        </div>
        <div className="text-[12px] text-textSoft">
          {[grille?.intervenant ?? verification.realise_par, verification.organisme].filter(Boolean).join(' · ') || '—'}
        </div>
        {/* Observations d'une VT à grille (modifiables depuis « Modifier ») : notes ajoutées par
            un import (ancien « Réalisé par », autre saisie du même jour), jamais cachées. */}
        {grille && verification.observations?.trim() && (
          <div className="text-[12px] text-textSoft whitespace-pre-line wrap-break-word" data-testid="vt-observations">
            Observations : {verification.observations.trim()}
          </div>
        )}
        {grille?.items.filter(i => i.cotation === 'AR').map(i => (
          <div key={i.id} className="text-[12px] text-textSoft">
            À réaliser : {vtItemLibelle(i.code)} — {i.ar_fait_le ? `fait le ${formatDateFr(i.ar_fait_le)}${i.ar_commentaire ? ` (${i.ar_commentaire})` : ''}` : derniere ? 'non marqué fait' : 'clôturé par une vérification technique interne plus récente'}
          </div>
        ))}
      </div>
      {grille ? (
        <Button
          size="sm"
          variant="ghost"
          type="button"
          className="inline-flex items-center gap-1.5"
          disabled={exportEnCours !== null}
          onClick={() => exporter(grille, appareil)}
          aria-label={`Exporter en PDF : ${libelle}`}
        >
          <FileDown size={12} /> {exportEnCours === grille.verification_id ? 'Export…' : 'Exporter en PDF'}
        </Button>
      ) : (
        <RapportPdf entite="verification" entiteId={verification.id} documents={documents} libelle={libelle} />
      )}
      <Button size="sm" variant="ghost" type="button" className="inline-flex items-center gap-1.5" onClick={onModifier} aria-label={`Modifier : ${libelle}`}>
        <Pencil size={12} /> Modifier
      </Button>
      <SuppressionLigne
        libelle={libelle}
        consequences={consequences}
        supprimer={() => api.verification.delete(verification.id)}
        invalider={['verifications', 'vtGrilles', 'documents']}
        succes="Vérification supprimée"
      />
    </li>
  );
}

type Modale =
  | { kind: 'grille'; grille?: VtInterneGrille; observations?: string | null }
  | { kind: 'simple'; verification?: VerificationTechnique }
  | { kind: 'ar'; echeance: AppareilEcheance }
  | null;

export default function VerificationTechniqueCard({ appareil, type, echeances, verifications, grilles, documents }: {
  appareil: Appareil;
  type: TypeVt;
  /** Échéances de l'appareil (appareilEcheances). */
  echeances: AppareilEcheance[];
  /** Vérifications de CET appareil. */
  verifications: VerificationTechnique[];
  grilles: VtInterneGrille[];
  documents: Document[];
}) {
  const [modale, setModale] = useState<Modale>(null);
  const { exporter, enCours } = useVtInternePdf();
  const interne = type === 'annuelle_interne';
  const echeance = echeances.find(e => e.kind === (interne ? 'vt_interne' : 'vt_externe'));
  const ars = interne ? echeances.filter(e => e.kind === 'ar') : [];
  const derniere = derniereVerification(verifications, type);
  // Décision du 07/12/2026 : la carte ne montre que la DERNIÈRE vérification de ce type ; les
  // plus anciennes sont dans l'onglet « Historique » (où elles restent modifiables). L'échéance
  // et les éléments « À réaliser » restent calculés sur toutes les données (appareilEcheances).
  const nombre = verifications.filter(v => v.type_ === type).length;
  const liste = derniere ? [derniere] : [];
  const titre = verificationTypeLabel(type);
  const periode = verificationPeriodLabel(type);
  const sub = derniere
    ? `Périodicité : ${periode}`
    : appareil.date_mise_en_service
    ? `Périodicité : ${periode} · aucune vérification saisie : première échéance à la mise en service + ${periode}`
    : `Périodicité : ${periode} · aucune vérification ni date de mise en service saisie`;
  const idBase = interne ? 'vt-interne' : 'vt-externe';

  return (
    <Card className="col-span-2" role="region" aria-label={titre}>
      <CardHead>
        <CardTitle>{titre}</CardTitle>
        <div className="flex gap-2">
          {interne && (
            <Button id={`${idBase}-grille-btn`} variant="primary" size="sm" className="inline-flex items-center gap-1.5 text-[12px]" onClick={() => setModale({ kind: 'grille' })}>
              <ClipboardList size={12} /> Remplir la grille
            </Button>
          )}
          <Button id={`${idBase}-simple-btn`} variant={interne ? 'ghost' : 'primary'} size="sm" className="inline-flex items-center gap-1.5 text-[12px]" onClick={() => setModale({ kind: 'simple' })}>
            <Plus size={12} /> {interne ? 'Saisie simple' : 'Saisir'}
          </Button>
        </div>
      </CardHead>
      <CardBody className="espace-y-2">
        <StatutEcheance
          label={titre}
          sub={sub}
          derniere={derniere ? jourIso(derniere.date_realisation) : null}
          deadline={echeance?.deadline}
          status={echeance?.status ?? 'non_applicable'}
        />
        {ars.length > 0 && (
          <ul className="espace-y-1.5" aria-label="Éléments à réaliser">
            {ars.map(a => (
              <li key={a.id} className="flex items-center gap-3 px-3 py-2 rounded-lg border border-border bg-surfaceHover">
                <div className="flex-1 text-[13px]">{a.libelle.replace(` — ${appareil.designation}`, '')}</div>
                <StatutBadge status="a_prevoir" />
                <Button size="sm" variant="ghost" type="button" onClick={() => setModale({ kind: 'ar', echeance: a })} aria-label={`Marquer comme fait : ${a.libelle}`}>
                  Marquer comme fait
                </Button>
              </li>
            ))}
          </ul>
        )}
        {liste.length > 0 ? (
          <ul className="divide-y divide-border border-t border-border" aria-label={`Dernière vérification — ${titre}`}>
            {liste.map(v => {
              const grille = grilles.find(g => g.verification_id === v.id);
              return (
                <LigneVerification
                  key={v.id}
                  appareil={appareil}
                  verification={v}
                  derniere={v.id === derniere?.id}
                  grille={grille}
                  documents={documents}
                  exporter={exporter}
                  exportEnCours={enCours}
                  onModifier={() => setModale(grille ? { kind: 'grille', grille, observations: v.observations } : { kind: 'simple', verification: v })}
                />
              );
            })}
          </ul>
        ) : null}
        {/* Rien à voir de plus sans aucune vérification : pas de lien sur une carte vide. */}
        {nombre > 0 && <LienHistorique appareilId={appareil.id} plus={Math.max(0, nombre - 1)} quoi={titre.toLowerCase()} />}
        {liste.length === 0 && (
          <p className="text-[13px] text-textSoft">
            Aucune vérification enregistrée.{interne ? ' Remplissez la grille, ou faites une saisie simple (date et rapport PDF).' : ' Cliquez sur « Saisir » (date et rapport PDF).'}
          </p>
        )}
      </CardBody>

      {modale?.kind === 'grille' && <VtGrilleModal appareil={appareil} grille={modale.grille} observations={modale.observations} onClose={() => setModale(null)} />}
      {modale?.kind === 'simple' && (
        <VerificationFormModal appareilId={appareil.id} type={type} verification={modale.verification} onClose={() => setModale(null)} />
      )}
      {modale?.kind === 'ar' && modale.echeance.itemId !== undefined && (
        <ArFaitModal itemId={modale.echeance.itemId} depuis={modale.echeance.depuis ?? ''} libelle={modale.echeance.libelle} onClose={() => setModale(null)} />
      )}
    </Card>
  );
}
