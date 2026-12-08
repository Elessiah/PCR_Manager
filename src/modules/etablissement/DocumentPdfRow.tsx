import { useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { Button } from '../../components/ui/Button';
import { api } from '../../lib/api';
import { formatDateFr, utcTimestampToLocalIso } from '../../lib/dates';
import { getErrorMessage } from '../../lib/errors';
import type { Document } from '../../types/domain';
import { useEtablissementId } from '../../context/EtablissementActifContext';

/** Préfixe du cache des documents joints à un établissement (K-bis, enregistrement, IRSN) ;
 *  clé complète : `etabDocumentsKey(id)`. */
export const ETAB_DOCUMENTS_KEY = ['kbis'] as const;
export const etabDocumentsKey = (etablissementId: number) => [...ETAB_DOCUMENTS_KEY, etablissementId] as const;

interface DocumentPdfRowProps {
  /** Document actuellement joint (le plus récent de ce type), ou null. */
  doc: Document | null;
  /** `document.type_document` : 'kbis', 'enregistrement', 'inventaire_irsn'… */
  typeDocument: string;
  /** Texte affiché quand aucun document n'est joint. Ex. « Extrait Kbis au format PDF (ex. kbis-2025.pdf). » */
  emptyHint: string;
  /** Messages (ex. « K-Bis enregistré », « Impossible de charger le K-Bis… »). */
  successMessage: string;
  uploadErrorMessage: string;
  openErrorMessage: string;
  /** Message affiché après le retrait du PDF (défaut : « Document retiré »). */
  removedMessage?: string;
  /** Libellé accessible des boutons (ex. « K-Bis »). */
  ariaLabel: string;
}

/**
 * Ligne « document PDF » d'une section de la fiche établissement (modèle : section K-Bis) :
 * charger un PDF, le remplacer (l'ancien fichier est supprimé), l'ouvrir ou le retirer.
 */
export default function DocumentPdfRow({
  doc,
  typeDocument,
  emptyHint,
  successMessage,
  uploadErrorMessage,
  openErrorMessage,
  removedMessage = 'Document retiré',
  ariaLabel,
}: DocumentPdfRowProps) {
  const queryClient = useQueryClient();
  // Lot T : documents de l'établissement actif (la fiche affichée), jamais d'un autre.
  const etablissementId = useEtablissementId();
  const [confirmRemove, setConfirmRemove] = useState(false);
  const removeMutation = useMutation({
    mutationFn: (id: number) => api.document.delete(id),
    onSuccess: () => {
      setConfirmRemove(false);
      queryClient.invalidateQueries({ queryKey: ETAB_DOCUMENTS_KEY });
      toast.success(removedMessage);
    },
    onError: err => {
      toast.error(getErrorMessage(err, 'Impossible de retirer le document'));
    },
  });
  const pickUploadMutation = useMutation({
    mutationFn: (replaceDocumentId: number | null) =>
      api.document.pickAndUpload({
        entityType: 'etablissement',
        entityId: etablissementId,
        typeDocument,
        replaceDocumentId,
      }),
    onSuccess: uploaded => {
      queryClient.invalidateQueries({ queryKey: ETAB_DOCUMENTS_KEY });
      if (uploaded) toast.success(successMessage);
    },
    onError: err => {
      toast.error(getErrorMessage(err, uploadErrorMessage));
    },
  });

  return (
    <div className="flex items-center gap-3 px-3.5 py-3 bg-surface2 border border-border rounded-lg" data-document-type={typeDocument}>
      <div className="w-9 h-11 rounded bg-white border border-borderStrong grid place-items-center text-danger text-[10px] font-bold tracking-wider">
        PDF
      </div>
      <div className="flex-1 min-w-0">
        <div className="font-semibold text-[13.5px] truncate">{doc ? doc.nom_fichier : 'Aucun document'}</div>
        <div className="text-textSoft text-[12px] mt-px">
          {doc ? `Mis à jour le ${formatDateFr(utcTimestampToLocalIso(doc.uploaded_at))}` : emptyHint}
        </div>
      </div>
      {!doc && (
        <Button
          size="sm"
          variant="primary"
          type="button"
          aria-label={`Charger le PDF — ${ariaLabel}`}
          onClick={() => pickUploadMutation.mutate(null)}
          disabled={pickUploadMutation.isPending}
        >
          {pickUploadMutation.isPending ? 'Chargement…' : 'Charger le PDF'}
        </Button>
      )}
      {doc && (
        <Button
          size="sm"
          variant="default"
          type="button"
          aria-label={`Remplacer — ${ariaLabel}`}
          onClick={() => pickUploadMutation.mutate(doc.id)}
          disabled={pickUploadMutation.isPending}
        >
          {pickUploadMutation.isPending ? 'Chargement…' : 'Remplacer'}
        </Button>
      )}
      {doc && !confirmRemove && (
        <Button
          size="sm"
          variant="default"
          type="button"
          aria-label={`Retirer — ${ariaLabel}`}
          onClick={() => setConfirmRemove(true)}
        >
          Retirer
        </Button>
      )}
      {doc && confirmRemove && (
        <>
          <Button
            size="sm"
            variant="dangerGhost"
            type="button"
            aria-label={`Confirmer le retrait — ${ariaLabel}`}
            onClick={() => removeMutation.mutate(doc.id)}
            disabled={removeMutation.isPending}
            autoFocus
          >
            {removeMutation.isPending ? 'Retrait…' : 'Confirmer le retrait'}
          </Button>
          <Button
            size="sm"
            variant="default"
            type="button"
            aria-label={`Annuler le retrait — ${ariaLabel}`}
            onClick={() => setConfirmRemove(false)}
            disabled={removeMutation.isPending}
          >
            Annuler
          </Button>
        </>
      )}
      {doc && (
        <Button
          size="sm"
          variant="primary"
          type="button"
          aria-label={`Ouvrir — ${ariaLabel}`}
          onClick={() => {
            api.document.open(doc.id).catch(err => {
              toast.error(getErrorMessage(err, openErrorMessage));
            });
          }}
        >
          Ouvrir
        </Button>
      )}
    </div>
  );
}
