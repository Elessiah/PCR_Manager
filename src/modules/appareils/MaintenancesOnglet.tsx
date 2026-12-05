// Onglet « Maintenances » de la fiche appareil (lot H) : pannes et maintenances préventives.
// Sans échéance ni effet sur le statut de l'appareil ; un PDF facultatif par ligne
// (bon d'intervention, rapport), dont l'absence crée l'action « Rapport manquant ».
import { useState } from 'react';
import { Pencil, Plus } from 'lucide-react';
import { api } from '../../lib/api';
import { Button } from '../../components/ui/Button';
import { Card, CardBody, CardHead, CardTitle } from '../../components/ui/Card';
import { formatDateFr } from '../../lib/dates';
import type { Document, MaintenancePreventive, Panne } from '../../types/domain';
import { PanneModal, PreventiveModal } from './MaintenanceModals';
import RapportPdf, { rapportDe } from './RapportPdf';
import SuppressionLigne, { consequenceRapport } from './SuppressionLigne';

const parDateDesc = <T extends { id: number }>(date: (x: T) => string) => (a: T, b: T) => date(b).localeCompare(date(a)) || b.id - a.id;

type Modale = { kind: 'panne'; panne?: Panne } | { kind: 'preventive'; preventive?: MaintenancePreventive } | null;

export default function MaintenancesOnglet({ appareilId, pannes, preventives, documents }: {
  appareilId: number;
  /** Pannes et préventives de CET appareil. */
  pannes: Panne[];
  preventives: MaintenancePreventive[];
  documents: Document[];
}) {
  const [modale, setModale] = useState<Modale>(null);
  const listePannes = [...pannes].sort(parDateDesc(p => p.date_panne));
  const listePreventives = [...preventives].sort(parDateDesc(p => p.date_maintenance));

  return (
    <div className="space-y-3.5">
      <Card role="region" aria-label="Pannes">
        <CardHead>
          <CardTitle>Pannes</CardTitle>
          <Button id="panne-ajouter-btn" variant="primary" size="sm" className="inline-flex items-center gap-1.5 text-[12px]" onClick={() => setModale({ kind: 'panne' })}>
            <Plus size={12} /> Déclarer une panne
          </Button>
        </CardHead>
        <CardBody>
          {listePannes.length === 0 ? (
            <p className="text-[13px] text-textSoft">Aucune panne enregistrée.</p>
          ) : (
            <ul className="divide-y divide-border">
              {listePannes.map(p => {
                const libelle = `panne « ${p.type_panne} » du ${formatDateFr(p.date_panne)}`;
                return (
                  <li key={p.id} className="py-2.5 flex flex-wrap items-center gap-x-4 gap-y-1.5" data-panne={p.id}>
                    <div className="font-mono text-[13px] w-24">{formatDateFr(p.date_panne)}</div>
                    <div className="flex-1 min-w-48">
                      <div className="text-[13px] font-medium">{p.type_panne}</div>
                      <div className="text-[12px] text-textSoft whitespace-pre-line">{p.constat}</div>
                    </div>
                    <RapportPdf entite="panne" entiteId={p.id} documents={documents} libelle={libelle} />
                    <Button size="sm" variant="ghost" type="button" className="inline-flex items-center gap-1.5" onClick={() => setModale({ kind: 'panne', panne: p })} aria-label={`Modifier : ${libelle}`}>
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
              })}
            </ul>
          )}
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
          {listePreventives.length === 0 ? (
            <p className="text-[13px] text-textSoft">Aucune maintenance préventive enregistrée.</p>
          ) : (
            <ul className="divide-y divide-border">
              {listePreventives.map(p => {
                const libelle = `maintenance préventive du ${formatDateFr(p.date_maintenance)}`;
                return (
                  <li key={p.id} className="py-2.5 flex flex-wrap items-center gap-x-4 gap-y-1.5" data-preventive={p.id}>
                    <div className="font-mono text-[13px] w-24">{formatDateFr(p.date_maintenance)}</div>
                    <div className="flex-1 min-w-48">
                      <div className="text-[13px] font-medium">{p.intervenant || 'Intervenant non renseigné'}</div>
                      {p.constat && <div className="text-[12px] text-textSoft whitespace-pre-line">{p.constat}</div>}
                    </div>
                    <RapportPdf entite="preventive" entiteId={p.id} documents={documents} libelle={libelle} />
                    <Button size="sm" variant="ghost" type="button" className="inline-flex items-center gap-1.5" onClick={() => setModale({ kind: 'preventive', preventive: p })} aria-label={`Modifier : ${libelle}`}>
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
              })}
            </ul>
          )}
        </CardBody>
      </Card>

      {modale?.kind === 'panne' && <PanneModal appareilId={appareilId} panne={modale.panne} onClose={() => setModale(null)} />}
      {modale?.kind === 'preventive' && <PreventiveModal appareilId={appareilId} preventive={modale.preventive} onClose={() => setModale(null)} />}
    </div>
  );
}
