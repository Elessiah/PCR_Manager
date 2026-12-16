import { useState, type FormEvent } from 'react';
import { useLocation, useNavigate } from 'react-router';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { Plus } from 'lucide-react';
import { toast } from 'sonner';
import { api } from '../../lib/api';
import { getErrorMessage } from '../../lib/errors';
import { formatSiret } from '../../lib/formats';
import { useEtablissementActif } from '../../context/EtablissementActifContext';
import { demanderNavigation } from '../ui/EditionSection';
import { Input, FormField, FormError } from '../ui/FormField';
import { FormActions, ModalShell } from '../../modules/appareils/AppareilModals';
import type { Etablissement } from '../../types/domain';

/** Nom affiché d'un établissement (un établissement pas encore renseigné n'a pas de nom). */
export function nomEtablissement(e: Pick<Etablissement, 'denomination'> | null | undefined): string {
  const nom = e?.denomination?.trim();
  return nom ? nom : 'Établissement sans nom';
}

/** Page de même rubrique après un changement d'établissement : la fiche d'un travailleur ou
 *  d'un appareil de l'établissement précédent n'a plus de sens. */
export function racineRubrique(pathname: string): string {
  const premier = pathname.split('/').filter(Boolean)[0];
  return premier ? `/${premier}` : '/';
}

/** Sélecteur de l'établissement actif (barre latérale, toujours visible) et création d'un autre
 *  établissement (lot T). */
export default function EtablissementSelecteur({ etablissement }: { etablissement: Etablissement | undefined }) {
  const { etablissementId, etablissements, choisir } = useEtablissementActif();
  const navigate = useNavigate();
  const location = useLocation();
  const [creation, setCreation] = useState(false);

  /** Passe sur l'établissement `id` et ouvre `cible`. Saisie en cours dans une section : la
   *  confirmation s'affiche, et le changement n'a lieu qu'après « Abandonner ». */
  const passerSur = (id: number, cible: string) => {
    const ok = demanderNavigation(cible, { avant: () => choisir(id), libelle: "Abandonner et changer d'établissement" });
    if (!ok) return;
    choisir(id);
    if (cible !== location.pathname) navigate(cible);
  };

  const changer = (id: number) => {
    if (id === etablissementId) return;
    passerSur(id, racineRubrique(location.pathname));
  };

  return (
    <div className="pt-3.5 mt-1.5">
      <div className="text-[11px] font-semibold text-textSoft uppercase tracking-[0.06em] px-2.5 pt-3.5 pb-1.5">
        Établissement
      </div>
      <div className="bg-surface2 border border-border rounded px-3 py-2.5 mx-1.5 my-1">
        {etablissements.length > 1 ? (
          <>
            <label htmlFor="etablissement-actif" className="sr-only">Établissement actif</label>
            <select
              id="etablissement-actif"
              data-testid="etablissement-actif"
              value={etablissementId}
              title={nomEtablissement(etablissement)}
              onChange={(e) => changer(Number(e.target.value))}
              className="w-full text-[12.5px] font-semibold leading-tight bg-surface border border-border rounded px-1.5 py-1 focus:outline-hidden focus:ring-2 focus:ring-accentSoft"
            >
              {etablissements.map((e) => (
                <option key={e.id} value={e.id}>{nomEtablissement(e)}</option>
              ))}
            </select>
          </>
        ) : (
          <div className="text-[12.5px] font-semibold leading-tight wrap-break-word" data-testid="etablissement-actif-nom">
            {etablissement ? nomEtablissement(etablissement) : '—'}
          </div>
        )}
        <div className="text-[11px] text-textSoft mt-1 wrap-break-word">
          {etablissement?.ville ?? '—'}
        </div>
        <div className="text-[10.5px] font-mono text-textSoft mt-1">
          {etablissement?.siret ? `SIRET ${formatSiret(etablissement.siret)}` : '—'}
        </div>
        <button
          type="button"
          onClick={() => setCreation(true)}
          className="mt-2 inline-flex items-center text-[11.5px] font-semibold text-accent hover:underline"
        >
          <Plus size={12} className="mr-1" aria-hidden="true" />
          Nouvel établissement…
        </button>
      </div>
      {creation && (
        <NouvelEtablissementModal
          onClose={() => setCreation(false)}
          onCree={(id) => {
            setCreation(false);
            passerSur(id, '/etablissement');
          }}
        />
      )}
    </div>
  );
}

function NouvelEtablissementModal({ onClose, onCree }: { onClose: () => void; onCree: (id: number) => void }) {
  const queryClient = useQueryClient();
  const [denomination, setDenomination] = useState('');
  const [erreur, setErreur] = useState<string | null>(null);
  const [erreurServeur, setErreurServeur] = useState<string | null>(null);

  const creer = useMutation({
    mutationFn: (nom: string) => api.etablissement.create({ denomination: nom }),
    onSuccess: async (id, nom) => {
      await queryClient.invalidateQueries({ queryKey: ['etablissements'] });
      // Liste non relue : le nouvel établissement n'y est pas, il ne peut pas devenir actif
      // (l'établissement actif reviendrait au premier sans le dire).
      const liste = queryClient.getQueryData<Etablissement[]>(['etablissements']);
      if (!Array.isArray(liste) || !liste.some((e) => e.id === id)) {
        onClose();
        toast.error(`Établissement « ${nom} » créé, mais la liste des établissements n'a pas pu être relue. Choisissez-le dans le sélecteur dans un instant.`);
        return;
      }
      toast.success(`Établissement « ${nom} » créé. Complétez sa fiche.`);
      onCree(id);
    },
    onError: (e) => setErreurServeur(getErrorMessage(e)),
  });

  const soumettre = (e: FormEvent) => {
    e.preventDefault();
    const nom = denomination.trim();
    if (!nom) {
      setErreur('La dénomination est obligatoire : indiquez le nom du nouvel établissement (ex. Clinique Saint-Louis).');
      document.getElementById('nouvel-etablissement-denomination')?.focus();
      return;
    }
    setErreur(null);
    setErreurServeur(null);
    creer.mutate(nom);
  };

  return (
    <ModalShell title="Nouvel établissement" onClose={onClose} dirty={denomination.trim() !== ''}>
      <form onSubmit={soumettre} noValidate className="espace-y-4">
        <p className="text-[13px] text-textMuted">
          Ses travailleurs, appareils, contrôles et délais d&apos;alerte sont séparés de ceux des autres
          établissements. Les autres informations se complètent ensuite dans sa fiche.
        </p>
        <FormField label="Dénomination" required error={erreur ?? undefined}>
          <Input
            id="nouvel-etablissement-denomination"
            value={denomination}
            autoFocus
            maxLength={200}
            placeholder="Ex. Clinique Saint-Louis"
            onChange={(e) => setDenomination(e.target.value)}
          />
        </FormField>
        <FormError>{erreurServeur}</FormError>
        <FormActions onCancel={onClose} pending={creer.isPending} submitLabel="Créer l'établissement" />
      </form>
    </ModalShell>
  );
}
