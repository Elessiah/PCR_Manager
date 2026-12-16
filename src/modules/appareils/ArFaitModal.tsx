// « Marquer comme fait » un élément « À réaliser » d'une vérification technique interne (lot H) :
// date de réalisation (jour par défaut, ni future ni antérieure à la vérification) et
// commentaire facultatif. Depuis la fiche appareil et la page Actions.
import { useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { api } from '../../lib/api';
import { formatDateFr, todayIso, validateDate } from '../../lib/dates';
import { getErrorMessage } from '../../lib/errors';
import { DateInput } from '../../components/ui/DateInput';
import { FormError, FormField, Textarea } from '../../components/ui/FormField';
import { FormActions, ModalShell } from './AppareilModals';

/** Date de réalisation d'un élément AR : obligatoire, jamais future, pas avant la vérification. */
export function validateArFait(date: string, depuis: string | null | undefined): string | null {
  const err = validateDate(date, { label: 'La date de réalisation', required: true, notFuture: true, min: '1950-01-01' });
  if (err) return err;
  if (depuis && date < depuis) {
    return `La date de réalisation ne peut pas précéder la vérification du ${formatDateFr(depuis)}.`;
  }
  return null;
}

export function ArFaitModal({ itemId, depuis, libelle, onClose }: {
  itemId: number;
  /** Date de la vérification (AAAA-MM-JJ). */
  depuis: string;
  libelle: string;
  onClose: () => void;
}) {
  const qc = useQueryClient();
  const [date, setDate] = useState(todayIso());
  const [commentaire, setCommentaire] = useState('');
  const [attempted, setAttempted] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);
  const erreur = validateArFait(date, depuis);

  const mutation = useMutation({
    mutationFn: () => api.vtInterne.arFait({ itemId, date, commentaire: commentaire.trim() || null }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['vtGrilles'] });
      toast.success('Action marquée comme faite');
      onClose();
    },
    onError: (err: unknown) => setSubmitError(getErrorMessage(err, "Impossible de marquer l'action comme faite")),
  });

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    setAttempted(true);
    if (erreur) {
      document.getElementById('ar-fait-date')?.focus();
      return;
    }
    setSubmitError(null);
    mutation.mutate();
  };

  return (
    <ModalShell title="Marquer comme fait" onClose={onClose}>
      <p className="text-sm text-textMuted">{libelle}</p>
      <form onSubmit={handleSubmit} className="espace-y-4" noValidate>
        <FormField label="Date de réalisation" required hint="Ex. 15/03/2025. Ni dans le futur, ni avant la vérification." error={attempted ? erreur ?? undefined : undefined}>
          <DateInput id="ar-fait-date" value={date} onChange={setDate} min={depuis} max={todayIso()} autoFocus />
        </FormField>
        <FormField label="Commentaire" hint="Facultatif. Ex. Voyant remplacé par le fournisseur.">
          <Textarea id="ar-fait-commentaire" value={commentaire} onChange={e => setCommentaire(e.target.value)} className="resize-none h-20" maxLength={2000} />
        </FormField>
        <FormError>{submitError}</FormError>
        <FormActions onCancel={onClose} pending={mutation.isPending} submitLabel="Marquer comme fait" />
      </form>
    </ModalShell>
  );
}
