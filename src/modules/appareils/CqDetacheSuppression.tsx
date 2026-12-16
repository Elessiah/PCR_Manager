// Contrôle détaché non réalisé (son CQ externe a été supprimé alors qu'il était renseigné) :
// il ne compte plus nulle part et ne peut plus être saisi, on peut donc le supprimer, après
// une confirmation en ligne. Les contrôles détachés réalisés restent (traces réglementaires).
// Repris de l'ancien bloc « Historique » de la carte CQ (lot R : onglet « Historique »).
import { useEffect, useRef, useState, type ReactNode } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { Trash2 } from 'lucide-react';
import { api } from '../../lib/api';
import { getErrorMessage } from '../../lib/errors';
import { Button } from '../../components/ui/Button';
import { FormError } from '../../components/ui/FormField';

export default function CqDetacheSuppression({ controleId, libelle, onDeleted, children }: {
  controleId: number;
  /** Ex. « Contrôle qualité partiel interne (3 mois) non réalisé, échéance du 01/01/2025 ». */
  libelle: string;
  onDeleted?: () => void;
  /** Rendu de la ligne, qui place le bouton « Supprimer ». */
  children: (bouton: ReactNode) => ReactNode;
}) {
  const qc = useQueryClient();
  const [confirmation, setConfirmation] = useState(false);
  const annulerRef = useRef<HTMLButtonElement>(null);
  const boutonRef = useRef<HTMLButtonElement>(null);

  const mutation = useMutation({
    mutationFn: () => api.controleQualite.delete(controleId),
    onSuccess: async () => {
      await qc.invalidateQueries({ queryKey: ['controles'] });
      onDeleted?.();
    },
    onError: () => {
      qc.invalidateQueries({ queryKey: ['controles'] });
    },
  });

  useEffect(() => {
    if (confirmation) annulerRef.current?.focus();
  }, [confirmation]);

  const fermer = () => {
    setConfirmation(false);
    mutation.reset();
    setTimeout(() => boutonRef.current?.focus(), 0);
  };

  const bouton = (
    <Button
      ref={boutonRef}
      variant="dangerGhost"
      size="sm"
      className="inline-flex items-center gap-1.5"
      onClick={() => setConfirmation(true)}
      disabled={confirmation}
      aria-expanded={confirmation}
      aria-label={`Supprimer le contrôle détaché : ${libelle}`}
    >
      <Trash2 size={12} /> Supprimer
    </Button>
  );

  return (
    <div>
      {children(bouton)}
      {confirmation && (
        <div
          role="group"
          aria-label={`Confirmer la suppression du contrôle détaché : ${libelle}`}
          className="mt-2 p-3 rounded-lg border border-dangerBorder bg-dangerBg espace-y-2"
          onKeyDown={e => {
            if (e.key === 'Escape' && !mutation.isPending) {
              e.stopPropagation();
              fermer();
            }
          }}
        >
          <p className="text-[13px] font-semibold text-danger">Supprimer ce contrôle détaché ?</p>
          <ul className="text-[12.5px] text-text espace-y-0.5 list-disc pl-5">
            <li>Ses informations saisies (réalisé par, organisme, observations) seront perdues.</li>
            <li>Cette action est irréversible.</li>
          </ul>
          {mutation.isError && (
            <FormError>{getErrorMessage(mutation.error, 'Impossible de supprimer le contrôle qualité')}</FormError>
          )}
          <div className="flex gap-2 justify-end">
            <Button ref={annulerRef} variant="ghost" size="sm" onClick={fermer} disabled={mutation.isPending}>
              Annuler
            </Button>
            <Button
              variant="primary"
              size="sm"
              className="bg-danger hover:bg-danger/90"
              onClick={() => mutation.mutate()}
              disabled={mutation.isPending}
            >
              {mutation.isPending ? 'Suppression...' : 'Confirmer la suppression'}
            </Button>
          </div>
        </div>
      )}
    </div>
  );
}
