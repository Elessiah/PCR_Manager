// Rapport PDF d'un contrôle ou d'une maintenance (lot H) : un seul PDF, facultatif, remplaçable.
// Fichier stocké en clair dans documents/ comme le K-bis (décision confirmée par l'utilisateur) ;
// ouverture directe et « Enregistrer sous… ». Sans PDF : « Rapport manquant ».
import { useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { FileText } from 'lucide-react';
import { api } from '../../lib/api';
import { getErrorMessage } from '../../lib/errors';
import { Badge } from '../../components/ui/Badge';
import { Button } from '../../components/ui/Button';
import type { Document } from '../../types/domain';

export type EntiteRapport = 'controle_qualite' | 'verification' | 'panne' | 'preventive';

/** Type de document du rapport (validators::type_document_rapport). */
export function typeDocumentRapport(entite: EntiteRapport): string {
  return entite === 'panne' ? 'bon_intervention' : 'rapport';
}

/** Rapport joint à une entité (le plus récent), ou null. */
export function rapportDe(documents: Document[], entite: EntiteRapport, id: number): Document | null {
  return documents
    .filter(d => d.entity_type === entite && d.entity_id === id && d.type_document === typeDocumentRapport(entite))
    .sort((a, b) => b.uploaded_at.localeCompare(a.uploaded_at) || b.id - a.id)[0] ?? null;
}

/** Case « Joindre le PDF après l'enregistrement » (création seulement). */
export function CaseJoindre({ id, checked, onChange, libelle }: { id: string; checked: boolean; onChange: (v: boolean) => void; libelle: string }) {
  return (
    <label htmlFor={id} className="flex items-center gap-2 text-sm text-textMuted cursor-pointer">
      <input id={id} type="checkbox" checked={checked} onChange={e => onChange(e.target.checked)} />
      {libelle}
    </label>
  );
}

/** Après la création : propose le PDF ; une annulation ou une erreur n'annule pas l'enregistrement. */
export async function joindreApresCreation(entite: EntiteRapport, id: number, nom: string): Promise<void> {
  try {
    await joindreRapport(entite, id, null);
  } catch (err) {
    toast.error(getErrorMessage(err, `Enregistré, mais impossible de joindre le ${nom} : joignez-le depuis la liste`));
  }
}

/** Joint (ou remplace) le rapport PDF d'une entité ; null si l'utilisateur annule. */
export function joindreRapport(entite: EntiteRapport, id: number, remplace: number | null) {
  return api.document.pickAndUpload({ entityType: entite, entityId: id, typeDocument: typeDocumentRapport(entite), replaceDocumentId: remplace });
}

export default function RapportPdf({ entite, entiteId, documents, libelle, lectureSeule = false }: {
  entite: EntiteRapport;
  entiteId: number;
  documents: Document[];
  /** Libellé accessible, ex. « VT externe du 12/03/2025 ». */
  libelle: string;
  /** Historique (lot R) : « Ouvrir » et « Enregistrer sous… » seulement (ni joindre, ni
   *  remplacer, ni retirer). */
  lectureSeule?: boolean;
}) {
  const qc = useQueryClient();
  const doc = rapportDe(documents, entite, entiteId);
  const [confirmRetrait, setConfirmRetrait] = useState(false);
  const nomRapport = entite === 'panne' ? "bon d'intervention" : 'rapport';

  const joindre = useMutation({
    mutationFn: () => joindreRapport(entite, entiteId, doc?.id ?? null),
    onSuccess: (d) => {
      qc.invalidateQueries({ queryKey: ['documents'] });
      if (d) toast.success(doc ? 'Rapport remplacé' : 'Rapport joint');
    },
    onError: (err) => toast.error(getErrorMessage(err, `Impossible de joindre le ${nomRapport}`)),
  });
  const retirer = useMutation({
    mutationFn: (id: number) => api.document.delete(id),
    onSuccess: () => {
      setConfirmRetrait(false);
      qc.invalidateQueries({ queryKey: ['documents'] });
      toast.success('Rapport retiré');
    },
    onError: (err) => toast.error(getErrorMessage(err, `Impossible de retirer le ${nomRapport}`)),
  });
  const enregistrerSous = useMutation({
    mutationFn: (id: number) => api.document.saveAs(id),
    onSuccess: (ok) => { if (ok) toast.success('Copie enregistrée'); },
    onError: (err) => toast.error(getErrorMessage(err, `Impossible d'enregistrer le ${nomRapport}`)),
  });

  if (!doc) {
    return (
      <div className="inline-flex items-center gap-2" data-rapport={`${entite}-${entiteId}`}>
        <Badge variant="neutral" icon={null}>{entite === 'panne' ? "Bon d'intervention manquant" : 'Rapport manquant'}</Badge>
        {!lectureSeule && <Button size="sm" variant="ghost" type="button" disabled={joindre.isPending} onClick={() => joindre.mutate()} aria-label={`Joindre le PDF — ${libelle}`}>
          {joindre.isPending ? 'Chargement…' : 'Joindre le PDF'}
        </Button>}
      </div>
    );
  }
  return (
    <div className="inline-flex items-center gap-1.5 flex-wrap" data-rapport={`${entite}-${entiteId}`}>
      <span className="inline-flex items-center gap-1 text-[12px] text-textMuted max-w-48 truncate" title={doc.nom_fichier}>
        <FileText size={12} className="shrink-0" /> {doc.nom_fichier}
      </span>
      <Button
        size="sm"
        variant="ghost"
        type="button"
        aria-label={`Ouvrir le PDF — ${libelle}`}
        onClick={() => api.document.open(doc.id).catch(err => toast.error(getErrorMessage(err, `Impossible d'ouvrir le ${nomRapport}`)))}
      >
        Ouvrir
      </Button>
      <Button size="sm" variant="ghost" type="button" aria-label={`Enregistrer sous — ${libelle}`} disabled={enregistrerSous.isPending} onClick={() => enregistrerSous.mutate(doc.id)}>
        Enregistrer sous…
      </Button>
      {!lectureSeule && <>
      <Button size="sm" variant="ghost" type="button" aria-label={`Remplacer le PDF — ${libelle}`} disabled={joindre.isPending} onClick={() => joindre.mutate()}>
        Remplacer
      </Button>
      {!confirmRetrait ? (
        <Button size="sm" variant="ghost" type="button" aria-label={`Retirer le PDF — ${libelle}`} onClick={() => setConfirmRetrait(true)}>
          Retirer
        </Button>
      ) : (
        <>
          <Button size="sm" variant="dangerGhost" type="button" autoFocus disabled={retirer.isPending} aria-label={`Confirmer le retrait du PDF — ${libelle}`} onClick={() => retirer.mutate(doc.id)}>
            Confirmer le retrait
          </Button>
          <Button size="sm" variant="ghost" type="button" onClick={() => setConfirmRetrait(false)}>Annuler</Button>
        </>
      )}
      </>}
    </div>
  );
}
