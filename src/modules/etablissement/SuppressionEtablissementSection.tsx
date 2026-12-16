import { useRef, useState, type FormEvent } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { Trash2 } from 'lucide-react';
import { Card, CardBody, CardHead, CardTitle } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { Input, FormField, FormError } from '../../components/ui/FormField';
import { api } from '../../lib/api';
import { getErrorMessage } from '../../lib/errors';
import { useEtablissementActif } from '../../context/EtablissementActifContext';
import type { Etablissement } from '../../types/domain';

/** Mot à taper pour confirmer la suppression : la dénomination, ou « SUPPRIMER » si
 *  l'établissement n'a pas de nom (même règle que `confirmation_attendue` côté Rust). */
export function confirmationAttendue(denomination: string | null | undefined): string {
  const d = (denomination ?? '').trim();
  return d ? d : 'SUPPRIMER';
}

/**
 * Suppression d'un établissement et de TOUTES ses données (lot T, décision utilisateur du
 * 08/12/2026) : confirmation forte (dénomination tapée, vérifiée aussi côté Rust). Le seul
 * établissement du poste ne se supprime pas : la réinitialisation de l'application sert à tout
 * effacer.
 */
export default function SuppressionEtablissementSection({ etablissement }: { etablissement: Etablissement }) {
  const { etablissements, choisir } = useEtablissementActif();
  const queryClient = useQueryClient();
  const [ouvert, setOuvert] = useState(false);
  const [saisie, setSaisie] = useState('');
  const [erreur, setErreur] = useState<string | null>(null);
  const boutonOuvrir = useRef<HTMLButtonElement>(null);
  const attendu = confirmationAttendue(etablissement.denomination);
  const autre = etablissements.find((e) => e.id !== etablissement.id) ?? null;
  const confirme = saisie.trim() === attendu;

  const supprimer = useMutation({
    mutationFn: () => api.etablissement.delete(etablissement.id, saisie),
    onSuccess: async () => {
      // Un autre établissement devient actif avant le rechargement : aucune page ne relit
      // l'établissement supprimé.
      if (autre) choisir(autre.id);
      toast.success(`Établissement « ${attendu} » supprimé, avec toutes ses données.`);
      await queryClient.invalidateQueries();
    },
    onError: (e) => setErreur(getErrorMessage(e, "Impossible de supprimer l'établissement")),
  });

  const soumettre = (e: FormEvent) => {
    e.preventDefault();
    if (!confirme || supprimer.isPending) return;
    setErreur(null);
    supprimer.mutate();
  };

  return (
    <Card className="xl:col-span-2 border-dangerBorder" data-testid="suppression-etablissement">
      <CardHead>
        <CardTitle className="text-danger">Supprimer l&apos;établissement</CardTitle>
      </CardHead>
      <CardBody className="espace-y-3">
        {!autre ? (
          <p className="text-[13px] text-textMuted">
            C&apos;est le seul établissement de ce poste : il ne peut pas être supprimé. Pour tout
            effacer, utilisez « Réinitialiser l&apos;application » depuis l&apos;écran de connexion (lien « Code perdu ? Réinitialiser l&apos;application »).
          </p>
        ) : !ouvert ? (
          <div className="flex flex-wrap items-center justify-between">
            <p className="text-[13px] text-textMuted mr-4 my-1">
              Efface définitivement cet établissement et toutes ses données : travailleurs, suivi
              médical et dosimétrique, évaluations, appareils, contrôles, maintenances et documents.
            </p>
            <Button ref={boutonOuvrir} type="button" variant="dangerGhost" onClick={() => setOuvert(true)} className="my-1">
              <Trash2 size={14} className="mr-1.5" aria-hidden="true" />
              Supprimer cet établissement…
            </Button>
          </div>
        ) : (
          <form onSubmit={soumettre} noValidate className="espace-y-3">
            <div role="alert" className="p-3 rounded border border-dangerBorder bg-dangerBg text-[13px] text-danger leading-snug">
              Cette suppression est définitive : toutes les données de « {attendu} » (travailleurs,
              suivi médical et dosimétrique, évaluations, appareils, contrôles, maintenances,
              documents joints) seront effacées de ce poste. Les autres établissements ne sont pas
              touchés. Elles ne pourront être retrouvées que dans une sauvegarde déjà exportée (une sauvegarde contient tous les établissements) : exportez-en une avant.
            </div>
            <FormField label={`Pour confirmer, tapez « ${attendu} »`} required>
              <Input
                id="suppression-etablissement-confirmation"
                value={saisie}
                autoFocus
                autoComplete="off"
                onChange={(e) => setSaisie(e.target.value)}
              />
            </FormField>
            <FormError>{erreur}</FormError>
            <div className="flex justify-end">
              <Button
                type="button"
                variant="ghost"
                className="mr-2"
                onClick={() => {
                  setOuvert(false);
                  setSaisie('');
                  setErreur(null);
                  setTimeout(() => boutonOuvrir.current?.focus(), 0);
                }}
              >
                Annuler
              </Button>
              <Button type="submit" variant="dangerGhost" disabled={!confirme || supprimer.isPending}>
                {supprimer.isPending ? 'Suppression…' : 'Supprimer définitivement'}
              </Button>
            </div>
          </form>
        )}
      </CardBody>
    </Card>
  );
}
