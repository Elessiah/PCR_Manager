// Modales des maintenances (lot H) : panne (type avec suggestions de tous les appareils, date,
// constat) et maintenance préventive (date ; constat et intervenant / société facultatifs).
// PDF (bon d'intervention, rapport) facultatif, joignable juste après l'enregistrement.
import { useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { api } from '../../lib/api';
import { todayIso, validateDate } from '../../lib/dates';
import { getErrorMessage } from '../../lib/errors';
import { suggestionsUniques } from '../../lib/vtInterne';
import { DateInput } from '../../components/ui/DateInput';
import { FormError, FormField, Input, Textarea } from '../../components/ui/FormField';
import type { MaintenancePreventive, Panne } from '../../types/domain';
import { FormActions, ModalShell, focusFirstError } from './AppareilModals';
import { CaseJoindre, joindreApresCreation } from './RapportPdf';
import { useEtablissementId } from '../../context/EtablissementActifContext';

/** Date d'une maintenance : obligatoire, jamais dans le futur. */
function erreurDate(label: string, v: string): string | null {
  return validateDate(v, { label, required: true, notFuture: true, min: '1950-01-01' });
}

export interface PanneErrors { typePanne?: string; datePanne?: string; constat?: string }

export function validatePanne(v: { typePanne: string; datePanne: string; constat: string }): PanneErrors {
  const e: PanneErrors = {};
  if (!v.typePanne.trim()) e.typePanne = 'Le type de panne est obligatoire. Ex. Défaut du générateur.';
  else if (v.typePanne.trim().length > 100) e.typePanne = 'Le type de panne : 100 caractères au maximum.';
  const d = erreurDate('La date de la réparation', v.datePanne);
  if (d) e.datePanne = d;
  if (!v.constat.trim()) e.constat = 'Le constat est obligatoire. Ex. Message d\'erreur E12, appareil arrêté.';
  else if (v.constat.trim().length > 2000) e.constat = 'Le constat : 2000 caractères au maximum.';
  return e;
}

export function PanneModal({ appareilId, panne, onClose }: { appareilId: number; panne?: Panne; onClose: () => void }) {
  const etablissementId = useEtablissementId();
  const qc = useQueryClient();
  const [typePanne, setTypePanne] = useState(panne?.type_panne ?? '');
  const [datePanne, setDatePanne] = useState(panne?.date_panne ?? todayIso());
  const [constat, setConstat] = useState(panne?.constat ?? '');
  const [joindre, setJoindre] = useState(false);
  const [attempted, setAttempted] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);

  // Types déjà saisis sur tous les appareils (casse et blancs ignorés, ordre alphabétique).
  const { data: pannes = [] } = useQuery({ queryKey: ['pannes', etablissementId], queryFn: () => api.panne.list(etablissementId) });
  const suggestions = suggestionsUniques(pannes.map(p => p.type_panne));

  const errors = validatePanne({ typePanne, datePanne, constat });
  const shown = (k: keyof PanneErrors) => (attempted ? errors[k] : undefined);

  const mutation = useMutation({
    mutationFn: async () => {
      const saisie = { typePanne: typePanne.trim(), datePanne, constat: constat.trim() };
      if (panne) {
        await api.panne.update({ id: panne.id, ...saisie });
        return;
      }
      const id = await api.panne.create({ appareilId, ...saisie });
      if (joindre) await joindreApresCreation('panne', id, "bon d'intervention");
    },
    // Fenêtre fermée une fois la liste relue (jamais de ligne en cache périmée renvoyée).
    onSuccess: async () => {
      await Promise.all([
        qc.invalidateQueries({ queryKey: ['pannes'] }),
        qc.invalidateQueries({ queryKey: ['documents'] }),
      ]);
      toast.success(panne ? 'Panne modifiée' : 'Panne enregistrée');
      onClose();
    },
    onError: (err: unknown) => setSubmitError(getErrorMessage(err, "Impossible d'enregistrer la panne")),
  });

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    setAttempted(true);
    if (Object.keys(errors).length > 0) {
      focusFirstError(errors, ['typePanne', 'datePanne', 'constat'] as const, 'panne');
      return;
    }
    setSubmitError(null);
    mutation.mutate();
  };

  return (
    <ModalShell title={panne ? 'Modifier la panne' : 'Nouvelle panne'} onClose={onClose}>
      <form onSubmit={handleSubmit} className="espace-y-4" noValidate>
        <FormField label="Type de panne" required hint="Texte libre ; les types déjà saisis sont proposés. Ex. Défaut du générateur." error={shown('typePanne')}>
          <Input id="panne-typePanne" list="panne-types" value={typePanne} onChange={e => setTypePanne(e.target.value)} maxLength={100} autoFocus />
        </FormField>
        <datalist id="panne-types">
          {suggestions.map(s => <option key={s} value={s} />)}
        </datalist>
        <FormField label="Date de la réparation" required hint="Ex. 15/03/2025. Ne peut pas être dans le futur." error={shown('datePanne')}>
          <DateInput id="panne-datePanne" value={datePanne} onChange={setDatePanne} max={todayIso()} />
        </FormField>
        <FormField label="Constat" required hint="Ce qui a été observé et fait." error={shown('constat')}>
          <Textarea id="panne-constat" value={constat} onChange={e => setConstat(e.target.value)} className="resize-none h-24" maxLength={2000} />
        </FormField>
        {!panne && <CaseJoindre id="panne-joindre" checked={joindre} onChange={setJoindre} libelle="Joindre le bon d'intervention (PDF) après l'enregistrement" />}
        <FormError>{submitError}</FormError>
        <FormActions onCancel={onClose} pending={mutation.isPending} submitLabel={panne ? 'Enregistrer' : 'Ajouter'} />
      </form>
    </ModalShell>
  );
}

export interface PreventiveErrors { dateMaintenance?: string; constat?: string; intervenant?: string }

export function validatePreventive(v: { dateMaintenance: string; constat: string; intervenant: string }): PreventiveErrors {
  const e: PreventiveErrors = {};
  const d = erreurDate('La date de la maintenance', v.dateMaintenance);
  if (d) e.dateMaintenance = d;
  if (v.constat.trim().length > 2000) e.constat = 'Le constat : 2000 caractères au maximum.';
  if (v.intervenant.trim().length > 200) e.intervenant = "L'intervenant / société : 200 caractères au maximum.";
  return e;
}

export function PreventiveModal({ appareilId, preventive, onClose }: { appareilId: number; preventive?: MaintenancePreventive; onClose: () => void }) {
  const etablissementId = useEtablissementId();
  const qc = useQueryClient();
  const [dateMaintenance, setDateMaintenance] = useState(preventive?.date_maintenance ?? todayIso());
  const [constat, setConstat] = useState(preventive?.constat ?? '');
  const [intervenant, setIntervenant] = useState(preventive?.intervenant ?? '');
  const [joindre, setJoindre] = useState(false);
  const [attempted, setAttempted] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);

  const { data: preventives = [] } = useQuery({ queryKey: ['preventives', etablissementId], queryFn: () => api.preventive.list(etablissementId) });
  const suggestions = suggestionsUniques(preventives.map(p => p.intervenant));

  const errors = validatePreventive({ dateMaintenance, constat, intervenant });
  const shown = (k: keyof PreventiveErrors) => (attempted ? errors[k] : undefined);

  const mutation = useMutation({
    mutationFn: async () => {
      const saisie = { dateMaintenance, constat: constat.trim() || null, intervenant: intervenant.trim() || null };
      if (preventive) {
        await api.preventive.update({ id: preventive.id, ...saisie });
        return;
      }
      const id = await api.preventive.create({ appareilId, ...saisie });
      if (joindre) await joindreApresCreation('preventive', id, 'rapport');
    },
    // Fenêtre fermée une fois la liste relue (jamais de ligne en cache périmée renvoyée).
    onSuccess: async () => {
      await Promise.all([
        qc.invalidateQueries({ queryKey: ['preventives'] }),
        qc.invalidateQueries({ queryKey: ['documents'] }),
      ]);
      toast.success(preventive ? 'Maintenance modifiée' : 'Maintenance enregistrée');
      onClose();
    },
    onError: (err: unknown) => setSubmitError(getErrorMessage(err, "Impossible d'enregistrer la maintenance")),
  });

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    setAttempted(true);
    if (Object.keys(errors).length > 0) {
      focusFirstError(errors, ['dateMaintenance', 'constat', 'intervenant'] as const, 'prev');
      return;
    }
    setSubmitError(null);
    mutation.mutate();
  };

  return (
    <ModalShell title={preventive ? 'Modifier la maintenance préventive' : 'Nouvelle maintenance préventive'} onClose={onClose}>
      <form onSubmit={handleSubmit} className="espace-y-4" noValidate>
        <FormField label="Date de la maintenance" required hint="Ex. 15/03/2025. Ne peut pas être dans le futur." error={shown('dateMaintenance')}>
          <DateInput id="prev-dateMaintenance" value={dateMaintenance} onChange={setDateMaintenance} max={todayIso()} autoFocus />
        </FormField>
        <FormField label="Intervenant / société" hint="Facultatif. Ex. Philips Healthcare." error={shown('intervenant')}>
          <Input id="prev-intervenant" list="prev-intervenants" value={intervenant} onChange={e => setIntervenant(e.target.value)} maxLength={200} />
        </FormField>
        <datalist id="prev-intervenants">
          {suggestions.map(s => <option key={s} value={s} />)}
        </datalist>
        <FormField label="Constat" hint="Facultatif." error={shown('constat')}>
          <Textarea id="prev-constat" value={constat} onChange={e => setConstat(e.target.value)} className="resize-none h-24" maxLength={2000} />
        </FormField>
        {!preventive && <CaseJoindre id="prev-joindre" checked={joindre} onChange={setJoindre} libelle="Joindre le rapport (PDF) après l'enregistrement" />}
        <FormError>{submitError}</FormError>
        <FormActions onCancel={onClose} pending={mutation.isPending} submitLabel={preventive ? 'Enregistrer' : 'Ajouter'} />
      </form>
    </ModalShell>
  );
}
