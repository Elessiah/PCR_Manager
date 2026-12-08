import { useState, useEffect, type FormEvent } from 'react';
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { api } from '../../lib/api';
import { getErrorMessage } from '../../lib/errors';
import { useEtablissementId } from '../../context/EtablissementActifContext';
import { formatSiret, normalizeEmail, normalizePhone, validatePhone, validateSiret } from '../../lib/formats';
import { Button } from '../ui/Button';
import { Input, Select, FormField, FormError } from '../ui/FormField';
import {
  ETAB_EXAMPLES,
  STATUTS_JURIDIQUES,
  focusFirstError,
  normalizeEtablissement,
  validateEtablissement,
  validateEtablissementField,
  type EtablissementErrors,
  type EtablissementField,
  type EtablissementFormValues,
} from '../../modules/etablissement/validation';

const ID_PREFIX = 'setup-';
/** Ordre visuel des champs validés (focus sur le premier en erreur). */
const FIELD_ORDER: EtablissementField[] = ['denomination', 'siret', 'code_postal', 'telephone', 'email'];

export default function FirstSetupModal() {
  const queryClient = useQueryClient();
  const etablissementId = useEtablissementId();

  // isDone = true : l'utilisateur a validé pendant cette session → reste fermé
  const [isDone, setIsDone] = useState(false);
  const [errors, setErrors] = useState<EtablissementErrors>({});
  const [formError, setFormError] = useState<string | null>(null);
  const [formData, setFormData] = useState<EtablissementFormValues>({
    denomination: '',
    statut_juridique: null,
    siret: null,
    adresse: null,
    code_postal: null,
    ville: null,
    telephone: null,
    email: null,
  });

  const { data: etablissement, isLoading } = useQuery({
    queryKey: ['etablissement', etablissementId],
    queryFn: () => api.etablissement.get(etablissementId),
    staleTime: 5 * 60 * 1000,
  });

  // Pré-remplissage depuis la DB (autres champs que denomination, qui doit être saisi par l'utilisateur)
  useEffect(() => {
    if (etablissement) {
      setFormData(prev => ({
        ...prev,
        statut_juridique: etablissement.statut_juridique,
        siret: etablissement.siret ? formatSiret(etablissement.siret) : etablissement.siret,
        adresse: etablissement.adresse,
        code_postal: etablissement.code_postal,
        ville: etablissement.ville,
        telephone: etablissement.telephone,
        email: etablissement.email,
      }));
    }
  }, [etablissement]);

  const updateMutation = useMutation({
    mutationFn: (values: EtablissementFormValues) =>
      api.etablissement.update({
        id: etablissementId,
        denomination: values.denomination,
        statutJuridique: values.statut_juridique,
        siret: values.siret,
        adresse: values.adresse,
        codePostal: values.code_postal,
        ville: values.ville,
        telephone: values.telephone,
        email: values.email,
        // Champ absent de cette fenêtre : `etablissement_update` réécrit toute l'identité, le site
        // déjà enregistré (import d'une sauvegarde) est renvoyé tel quel au lieu d'être effacé.
        siteInternet: etablissement?.site_internet ?? null,
      }),
    onSuccess: () => {
      // Fermeture immédiate + feedback, sans attendre le refetch de la query
      setIsDone(true);
      queryClient.invalidateQueries({ queryKey: ['etablissement'] });
      queryClient.invalidateQueries({ queryKey: ['etablissements'] });
      toast.success('Établissement configuré avec succès !');
    },
    onError: (err: unknown) => {
      const msg = getErrorMessage(err, 'Impossible d\'enregistrer l\'établissement');
      setFormError(msg);
      toast.error(msg);
    },
  });

  const handleChange = (field: keyof EtablissementFormValues, value: string | null) => {
    const next = { ...formData, [field]: value };
    setFormData(next);
    // L'erreur affichée se met à jour (et disparaît) dès que la saisie est corrigée.
    if (errors[field as EtablissementField]) {
      const msg = validateEtablissementField(field as EtablissementField, next);
      setErrors(prev => ({ ...prev, [field]: msg ?? undefined }));
    }
  };

  const handleBlur = (field: EtablissementField) => {
    let next = formData;
    if (field === 'siret' && formData.siret && !validateSiret(formData.siret)) {
      next = { ...formData, siret: formatSiret(formData.siret) };
    } else if (field === 'telephone' && formData.telephone && !validatePhone(formData.telephone)) {
      next = { ...formData, telephone: normalizePhone(formData.telephone) };
    } else if (field === 'email' && formData.email) {
      next = { ...formData, email: normalizeEmail(formData.email) };
    }
    if (next !== formData) setFormData(next);
    // Pas d'erreur « obligatoire » au simple passage dans le champ vide de la dénomination.
    if (field === 'denomination' && !next.denomination.trim() && !errors.denomination) return;
    const msg = validateEtablissementField(field, next);
    setErrors(prev => ({ ...prev, [field]: msg ?? undefined }));
  };

  const handleSubmit = (e: FormEvent) => {
    e.preventDefault();
    const errs = validateEtablissement(formData);
    setErrors(errs);
    if (Object.keys(errs).length > 0) {
      setFormError(null);
      focusFirstError(errs, ID_PREFIX, FIELD_ORDER);
      return;
    }
    setFormError(null);
    updateMutation.mutate(normalizeEtablissement(formData));
  };

  // Priorité : isDone > isLoading > données
  if (isDone) return null;
  if (isLoading) return null;
  if (etablissement && etablissement.denomination.trim() !== '' && etablissement.denomination !== 'Cabinet Cardio Démo') return null;

  return (
    <div style={{ marginTop: 0 }} className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-sm">
      <div
        role="dialog"
        aria-modal="true"
        aria-labelledby="first-setup-title"
        className="max-w-lg w-full mx-4 max-h-[92vh] overflow-y-auto rounded-xl border border-border bg-surface shadow-2xl p-8 space-y-6"
      >
        <div className="space-y-2">
          <h2 id="first-setup-title" className="text-lg font-bold text-text">
            Bienvenue dans PCR Manager
          </h2>
          <p className="text-sm text-textMuted">
            Avant de commencer, renseignez les informations de votre établissement.
            Seule la <strong>dénomination</strong> est obligatoire : les autres champs
            pourront être complétés plus tard depuis la page « Établissement ».
          </p>
          <p className="text-xs text-textSoft">
            Astuce : toutes ces informations figurent sur votre extrait Kbis.
          </p>
        </div>

        <form noValidate onSubmit={handleSubmit} className="space-y-4">
          <FormError>{formError}</FormError>

          <FormField
            label="Dénomination / raison sociale"
            required
            hint={`Nom officiel de la structure. ${ETAB_EXAMPLES.denomination}`}
            error={errors.denomination}
          >
            <Input
              id={`${ID_PREFIX}denomination`}
              type="text"
              placeholder="Ex. Clinique Saint-Louis"
              value={formData.denomination}
              onChange={e => handleChange('denomination', e.target.value)}
              onBlur={() => handleBlur('denomination')}
              autoFocus
            />
          </FormField>

          <FormField label="Statut juridique" hint="Forme juridique indiquée sur le Kbis (ex. SAS, SCM…)">
            <Select
              id={`${ID_PREFIX}statut_juridique`}
              value={formData.statut_juridique || ''}
              onChange={e => handleChange('statut_juridique', e.target.value || null)}
            >
              <option value="">-- Sélectionner --</option>
              {STATUTS_JURIDIQUES.map(statut => (
                <option key={statut} value={statut}>
                  {statut}
                </option>
              ))}
            </Select>
          </FormField>

          <FormField
            label="Numéro SIRET"
            hint={`14 chiffres, espaces acceptés — en tête de votre Kbis. ${ETAB_EXAMPLES.siret}`}
            error={errors.siret}
          >
            <Input
              id={`${ID_PREFIX}siret`}
              type="text"
              inputMode="numeric"
              placeholder="732 829 320 00074"
              maxLength={20}
              className="font-mono"
              value={formData.siret || ''}
              onChange={e => handleChange('siret', e.target.value.replace(/[^\d\s]/g, '') || null)}
              onBlur={() => handleBlur('siret')}
            />
          </FormField>

          <FormField label="Adresse" hint={`Numéro et voie. ${ETAB_EXAMPLES.adresse}`}>
            <Input
              id={`${ID_PREFIX}adresse`}
              type="text"
              placeholder="12 rue de la République"
              autoComplete="street-address"
              value={formData.adresse || ''}
              onChange={e => handleChange('adresse', e.target.value || null)}
            />
          </FormField>

          <div className="grid grid-cols-[8rem_1fr] gap-3">
            <FormField label="Code postal" hint={`5 chiffres. ${ETAB_EXAMPLES.codePostal}`} error={errors.code_postal}>
              <Input
                id={`${ID_PREFIX}code_postal`}
                type="text"
                inputMode="numeric"
                placeholder="75015"
                maxLength={6}
                autoComplete="postal-code"
                className="font-mono"
                value={formData.code_postal || ''}
                onChange={e => handleChange('code_postal', e.target.value.replace(/[^\d\s]/g, '') || null)}
                onBlur={() => handleBlur('code_postal')}
              />
            </FormField>

            <FormField label="Ville" hint={ETAB_EXAMPLES.ville}>
              <Input
                id={`${ID_PREFIX}ville`}
                type="text"
                placeholder="Lyon"
                autoComplete="address-level2"
                value={formData.ville || ''}
                onChange={e => handleChange('ville', e.target.value || null)}
              />
            </FormField>
          </div>

          <FormField label="Téléphone" hint={`Standard ou secrétariat. ${ETAB_EXAMPLES.telephone}`} error={errors.telephone}>
            <Input
              id={`${ID_PREFIX}telephone`}
              type="tel"
              inputMode="tel"
              placeholder="04 72 12 34 56"
              value={formData.telephone || ''}
              onChange={e => handleChange('telephone', e.target.value || null)}
              onBlur={() => handleBlur('telephone')}
            />
          </FormField>

          <FormField label="Email" hint={`Adresse de contact générale. ${ETAB_EXAMPLES.email}`} error={errors.email}>
            <Input
              id={`${ID_PREFIX}email`}
              type="email"
              autoComplete="email"
              placeholder="contact@clinique.fr"
              value={formData.email || ''}
              onChange={e => handleChange('email', e.target.value || null)}
              onBlur={() => handleBlur('email')}
            />
          </FormField>

          <Button
            type="submit"
            variant="primary"
            className="w-full mt-2"
            disabled={updateMutation.isPending}
          >
            {updateMutation.isPending ? 'Enregistrement…' : 'Enregistrer et continuer'}
          </Button>
        </form>
      </div>
    </div>
  );
}
