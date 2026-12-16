// Onglet « Maintenances » de la fiche appareil (lot H) : pannes et maintenances préventives.
// Sans échéance ni effet sur le statut de l'appareil ; un PDF facultatif par ligne
// (bon d'intervention, rapport), dont l'absence crée l'action « Rapport manquant ».
// Décision du 07/12/2026 : seules la dernière panne et la dernière préventive sont montrées ici ;
// toutes sont dans l'onglet « Historique », où elles restent modifiables. La date d'une panne
// est la date de la réparation (libellé seulement : la colonne reste `date_panne`).
import { useState } from 'react';
import { Pencil, Plus } from 'lucide-react';
import { api } from '../../lib/api';
import { Button } from '../../components/ui/Button';
import { Card, CardBody, CardHead, CardTitle } from '../../components/ui/Card';
import { formatDateFr } from '../../lib/dates';
import { jourDeTri } from '../../lib/deadlines';
import type { Document, MaintenancePreventive, Panne } from '../../types/domain';
import { PanneModal, PreventiveModal } from './MaintenanceModals';
import RapportPdf, { rapportDe } from './RapportPdf';
import SuppressionLigne, { consequenceRapport } from './SuppressionLigne';
import LienHistorique from './LienHistorique';

/** Entrée la plus récente (jours comparés par `jourDeTri`, comme l'onglet « Historique » : une
 *  date illisible ne passe jamais devant une date lisible), puis id le plus grand. */
export function plusRecente<T extends { id: number }>(liste: T[], date: (x: T) => string): T | undefined {
  return [...liste].sort((a, b) => jourDeTri(date(b)).localeCompare(jourDeTri(date(a))) || b.id - a.id)[0];
}

/** Libellé accessible d'une panne (la date est celle de la réparation). */
export function libellePanne(p: Pick<Panne, 'type_panne' | 'date_panne'>): string {
  return `panne « ${p.type_panne} » réparée le ${formatDateFr(p.date_panne)}`;
}

/** Ligne d'une panne (onglet « Maintenances » et onglet « Historique ») : rapport, modifier, supprimer. */
export function LignePanne({ panne: p, documents, onModifier, titre }: { panne: Panne; documents: Document[]; onModifier: () => void; titre?: string }) {
  const libelle = libellePanne(p);
  return (
    <li className="py-2.5 flex flex-wrap items-center gap-x-4 gap-y-1.5" data-panne={p.id}>
      <div className="font-mono text-[13px] w-24">{formatDateFr(p.date_panne)}</div>
      <div className="flex-1 min-w-48">
        {titre && <div className="text-[12px] text-textMuted">{titre}</div>}
        <div className="text-[13px] font-medium">{p.type_panne}</div>
        <div className="text-[12px] text-textSoft whitespace-pre-line">{p.constat}</div>
      </div>
      <RapportPdf entite="panne" entiteId={p.id} documents={documents} libelle={libelle} />
      <Button size="sm" variant="ghost" type="button" className="inline-flex items-center gap-1.5" onClick={onModifier} aria-label={`Modifier : ${libelle}`}>
        <Pencil size={12} /> Modifier
      </Button>
      <SuppressionLigne
        libelle={libelle}
        consequences={consequenceRapport(Boolean(rapportDe(documents, 'panne', p.id)), "bon d'intervention PDF")}
        supprimer={() => api.panne.delete(p.id)}
        invalider={['pannes', 'documents']}
        succes="Panne supprimée"
      />
    </li>
  );
}

/** Ligne d'une maintenance préventive (onglet « Maintenances » et onglet « Historique »). */
export function LignePreventive({ preventive: p, documents, onModifier, titre }: { preventive: MaintenancePreventive; documents: Document[]; onModifier: () => void; titre?: string }) {
  const libelle = `maintenance préventive du ${formatDateFr(p.date_maintenance)}`;
  return (
    <li className="py-2.5 flex flex-wrap items-center gap-x-4 gap-y-1.5" data-preventive={p.id}>
      <div className="font-mono text-[13px] w-24">{formatDateFr(p.date_maintenance)}</div>
      <div className="flex-1 min-w-48">
        {titre && <div className="text-[12px] text-textMuted">{titre}</div>}
        <div className="text-[13px] font-medium">{p.intervenant || 'Intervenant non renseigné'}</div>
        {p.constat && <div className="text-[12px] text-textSoft whitespace-pre-line">{p.constat}</div>}
      </div>
      <RapportPdf entite="preventive" entiteId={p.id} documents={documents} libelle={libelle} />
      <Button size="sm" variant="ghost" type="button" className="inline-flex items-center gap-1.5" onClick={onModifier} aria-label={`Modifier : ${libelle}`}>
        <Pencil size={12} /> Modifier
      </Button>
      <SuppressionLigne
        libelle={libelle}
        consequences={consequenceRapport(Boolean(rapportDe(documents, 'preventive', p.id)))}
        supprimer={() => api.preventive.delete(p.id)}
        invalider={['preventives', 'documents']}
        succes="Maintenance supprimée"
      />
    </li>
  );
}

type Modale = { kind: 'panne'; panne?: Panne } | { kind: 'preventive'; preventive?: MaintenancePreventive } | null;

export default function MaintenancesOnglet({ appareilId, pannes, preventives, documents }: {
  appareilId: number;
  /** Pannes et préventives de CET appareil. */
  pannes: Panne[];
  preventives: MaintenancePreventive[];
  documents: Document[];
}) {
  const [modale, setModale] = useState<Modale>(null);
  const dernierePanne = plusRecente(pannes, p => p.date_panne);
  const dernierePreventive = plusRecente(preventives, p => p.date_maintenance);

  return (
    <div className="espace-y-3.5">
      <Card role="region" aria-label="Pannes">
        <CardHead>
          <CardTitle>Pannes</CardTitle>
          <Button id="panne-ajouter-btn" variant="primary" size="sm" className="inline-flex items-center gap-1.5 text-[12px]" onClick={() => setModale({ kind: 'panne' })}>
            <Plus size={12} /> Déclarer une panne
          </Button>
        </CardHead>
        <CardBody>
          {!dernierePanne ? (
            <p className="text-[13px] text-textSoft">Aucune panne enregistrée.</p>
          ) : (
            <ul className="divide-y divide-border" aria-label="Dernière panne">
              <LignePanne panne={dernierePanne} documents={documents} onModifier={() => setModale({ kind: 'panne', panne: dernierePanne })} />
            </ul>
          )}
          {pannes.length > 0 && <LienHistorique appareilId={appareilId} plus={pannes.length - 1} quoi="pannes" />}
        </CardBody>
      </Card>

      <Card role="region" aria-label="Maintenances préventives">
        <CardHead>
          <CardTitle>Maintenances préventives</CardTitle>
          <Button id="preventive-ajouter-btn" variant="primary" size="sm" className="inline-flex items-center gap-1.5 text-[12px]" onClick={() => setModale({ kind: 'preventive' })}>
            <Plus size={12} /> Ajouter une maintenance
          </Button>
        </CardHead>
        <CardBody>
          {!dernierePreventive ? (
            <p className="text-[13px] text-textSoft">Aucune maintenance préventive enregistrée.</p>
          ) : (
            <ul className="divide-y divide-border" aria-label="Dernière maintenance préventive">
              <LignePreventive preventive={dernierePreventive} documents={documents} onModifier={() => setModale({ kind: 'preventive', preventive: dernierePreventive })} />
            </ul>
          )}
          {preventives.length > 0 && <LienHistorique appareilId={appareilId} plus={preventives.length - 1} quoi="maintenances préventives" />}
        </CardBody>
      </Card>

      {modale?.kind === 'panne' && <PanneModal appareilId={appareilId} panne={modale.panne} onClose={() => setModale(null)} />}
      {modale?.kind === 'preventive' && <PreventiveModal appareilId={appareilId} preventive={modale.preventive} onClose={() => setModale(null)} />}
    </div>
  );
}
