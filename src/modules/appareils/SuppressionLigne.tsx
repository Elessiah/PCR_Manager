// Suppression d'une ligne (vérification, panne, maintenance préventive) avec confirmation en ligne
// qui liste ce qui sera supprimé (lot H : la suppression emporte aussi le rapport PDF).
import { useEffect, useRef, useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { Trash2 } from 'lucide-react';
import { Button } from '../../components/ui/Button';
import { FormError } from '../../components/ui/FormField';
import { getErrorMessage } from '../../lib/errors';

export default function SuppressionLigne({ libelle, consequences, supprimer, invalider, succes }: {
  /** Ex. « vérification technique externe du 12/03/2025 ». */
  libelle: string;
  /** Ce qui sera supprimé avec la ligne (une phrase par élément). */
  consequences: string[];
  supprimer: () => Promise<void>;
  /** Clés React Query à rafraîchir après la suppression. */
  invalider: string[];
  succes: string;
}) {
  const qc = useQueryClient();
  const [confirmation, setConfirmation] = useState(false);
  const annulerRef = useRef<HTMLButtonElement>(null);
  const boutonRef = useRef<HTMLButtonElement>(null);
  const mutation = useMutation({
    mutationFn: supprimer,
    onSuccess: () => {
      for (const key of invalider) qc.invalidateQueries({ queryKey: [key] });
      toast.success(succes);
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

  return (
    <>
      <Button
        ref={boutonRef}
        variant="dangerGhost"
        size="sm"
        type="button"
        className="inline-flex items-center gap-1.5"
        onClick={() => setConfirmation(true)}
        disabled={confirmation}
        aria-expanded={confirmation}
        aria-label={`Supprimer : ${libelle}`}
      >
        <Trash2 size={12} /> Supprimer
      </Button>
      {confirmation && (
        <div
          role="group"
          aria-label={`Confirmer la suppression : ${libelle}`}
          className="basis-full mt-2 p-3 rounded-lg border border-dangerBorder bg-dangerBg espace-y-2"
          onKeyDown={e => {
            if (e.key === 'Escape' && !mutation.isPending) {
              e.stopPropagation();
              fermer();
            }
          }}
        >
          <p className="text-[13px] font-semibold text-danger">Supprimer la {libelle} ?</p>
          <ul className="text-[12.5px] text-text espace-y-0.5 list-disc pl-5">
            {consequences.map(c => <li key={c}>{c}</li>)}
            <li>Cette action est irréversible.</li>
          </ul>
          {mutation.isError && <FormError>{getErrorMessage(mutation.error, 'Impossible de supprimer')}</FormError>}
          <div className="flex gap-2 justify-end">
            <Button ref={annulerRef} variant="ghost" size="sm" type="button" onClick={fermer} disabled={mutation.isPending}>Annuler</Button>
            <Button variant="primary" size="sm" type="button" className="bg-danger hover:bg-danger/90" onClick={() => mutation.mutate()} disabled={mutation.isPending}>
              {mutation.isPending ? 'Suppression...' : 'Confirmer la suppression'}
            </Button>
          </div>
        </div>
      )}
    </>
  );
}

/** Phrase « son rapport PDF sera aussi supprimé » si un rapport est joint. */
export function consequenceRapport(aUnRapport: boolean, nom = 'rapport PDF'): string[] {
  return aUnRapport ? [`Son ${nom} joint sera aussi supprimé.`] : [];
}
