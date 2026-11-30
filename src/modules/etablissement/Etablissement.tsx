import React, { useState } from 'react';
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { Edit, Save } from 'lucide-react';
import { Button } from '../../components/ui/Button';
import { Card, CardBody, CardHead, CardTitle } from '../../components/ui/Card';
import { Badge } from '../../components/ui/Badge';
import { PageHead } from '../../components/ui/PageHead';
import { Field, Label, Input, Select, FormField, FormError } from '../../components/ui/FormField';
import { api } from '../../lib/api';
import { getErrorMessage } from '../../lib/errors';
import { formatDateFr } from '../../lib/dates';
import { formatSiret, normalizeEmail, normalizePhone, validatePhone, validateSiret } from '../../lib/formats';
import type { Etablissement as EtablissementType } from '../../types/domain';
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
} from './validation';

const ID_PREFIX = 'etab-';

type FormValues = EtablissementFormValues & { site_internet: string | null };

function fromEtablissement(e: EtablissementType): FormValues {
  return {
    denomination: e.denomination,
    statut_juridique: e.statut_juridique,
    siret: e.siret ? formatSiret(e.siret) : e.siret,
    adresse: e.adresse,
    code_postal: e.code_postal,
    ville: e.ville,
    telephone: e.telephone,
    email: e.email,
    site_internet: e.site_internet,
  };
}

function ReadValue({ children, mono }: { children: React.ReactNode; mono?: boolean }) {
  return (
    <div className={`px-3 py-2 bg-surface2 border border-border rounded text-sm text-text${mono ? ' font-mono' : ''}`}>
      {children || '—'}
    </div>
  );
}

export default function Etablissement() {
  const queryClient = useQueryClient();
  const [isEditing, setIsEditing] = useState(false);
  const [errors, setErrors] = useState<EtablissementErrors>({});
  const [formError, setFormError] = useState<string | null>(null);
  const [formData, setFormData] = useState<FormValues>({
    denomination: '',
    statut_juridique: null,
    siret: null,
    adresse: null,
    code_postal: null,
    ville: null,
    telephone: null,
    email: null,
    site_internet: null,
  });

  const { data: etablissement, isLoading } = useQuery({
    queryKey: ['etablissement', 1],
    queryFn: () => api.etablissement.get(1),
    staleTime: 5 * 60 * 1000,
  });

  const { data: kbisDocs = [] } = useQuery({
    queryKey: ['kbis', 1],
    queryFn: () => api.document.listForEntity('etablissement', 1),
    enabled: !!etablissement,
  });
  const kbisDoc = (kbisDocs ?? []).find(d => d.type_document === 'kbis') ?? null;

  const pickUploadMutation = useMutation({
    mutationFn: (replaceDocumentId: number | null) =>
      api.document.pickAndUpload({
        entityType: 'etablissement',
        entityId: 1,
        typeDocument: 'kbis',
        replaceDocumentId,
      }),
    onSuccess: doc => {
      queryClient.invalidateQueries({ queryKey: ['kbis', 1] });
      if (doc) toast.success('K-Bis enregistré');
    },
    onError: err => {
      toast.error(getErrorMessage(err, 'Impossible de charger le K-Bis (un fichier PDF est attendu)'));
    },
  });

  React.useEffect(() => {
    if (etablissement) setFormData(fromEtablissement(etablissement));
  }, [etablissement]);

  const updateMutation = useMutation({
    mutationFn: (values: FormValues) =>
      api.etablissement.update({
        id: 1,
        denomination: values.denomination,
        statutJuridique: values.statut_juridique,
        siret: values.siret,
        adresse: values.adresse,
        codePostal: values.code_postal,
        ville: values.ville,
        telephone: values.telephone,
        email: values.email,
        siteInternet: values.site_internet,
      }),
    onSuccess: () => {
      queryClient.invalidateQueries({ queryKey: ['etablissement'] });
      setIsEditing(false);
      setFormError(null);
      toast.success('Établissement mis à jour avec succès');
    },
    onError: err => {
      const msg = getErrorMessage(err, 'Impossible d\'enregistrer l\'établissement');
      setFormError(msg);
      toast.error(msg);
    },
  });

  const handleChange = (field: keyof FormValues, value: string | null) => {
    const next = { ...formData, [field]: value };
    setFormData(next);
    // L'erreur s'efface (ou se met à jour) dès que l'utilisateur corrige.
    if (errors[field as EtablissementField]) {
      const msg = validateEtablissementField(field as EtablissementField, next);
      setErrors(prev => ({ ...prev, [field]: msg ?? undefined }));
    }
  };

  const handleBlur = (field: EtablissementField) => {
    let next = formData;
    // Mise en forme douce à la sortie du champ quand la valeur est valide.
    if (field === 'siret' && formData.siret && !validateSiret(formData.siret)) {
      next = { ...formData, siret: formatSiret(formData.siret) };
    } else if (field === 'telephone' && formData.telephone && !validatePhone(formData.telephone)) {
      next = { ...formData, telephone: normalizePhone(formData.telephone) };
    } else if (field === 'email' && formData.email) {
      next = { ...formData, email: normalizeEmail(formData.email) };
    }
    if (next !== formData) setFormData(next);
    const msg = validateEtablissementField(field, next);
    setErrors(prev => ({ ...prev, [field]: msg ?? undefined }));
  };

  const handleCancel = () => {
    if (etablissement) setFormData(fromEtablissement(etablissement));
    setErrors({});
    setFormError(null);
    setIsEditing(false);
  };

  const handleSave = (e?: React.FormEvent) => {
    e?.preventDefault();
    const errs = validateEtablissement(formData);
    setErrors(errs);
    if (Object.keys(errs).length > 0) {
      setFormError('Certains champs sont à corriger : voir les messages en rouge sous les champs.');
      focusFirstError(errs, ID_PREFIX);
      return;
    }
    setFormError(null);
    updateMutation.mutate(normalizeEtablissement(formData));
  };

  const siretValid = !!formData.siret && validateSiret(formData.siret) === null;

  if (isLoading) {
    return (
      <div className="p-8 text-textMuted text-sm">
        Chargement des données de l'établissement...
      </div>
    );
  }

  if (!etablissement) {
    return (
      <div className="p-8 text-textMuted text-sm">
        Établissement non trouvé
      </div>
    );
  }

  return (
    <div className="space-y-4">
      <PageHead
        title="Établissement"
        sub="Informations administratives et documents réglementaires"
        actions={
          isEditing ? (
            <>
              <Button
                variant="ghost"
                type="button"
                onClick={handleCancel}
                disabled={updateMutation.isPending}
              >
                Annuler
              </Button>
              <Button
                variant="primary"
                type="submit"
                form="etablissement-form"
                disabled={updateMutation.isPending}
                className="inline-flex gap-2"
              >
                <Save size={14} />
                {updateMutation.isPending ? 'Enregistrement…' : 'Enregistrer'}
              </Button>
            </>
          ) : (
            <Button
              variant="default"
              type="button"
              onClick={() => setIsEditing(true)}
              className="inline-flex gap-2"
            >
              <Edit size={14} />
              Modifier
            </Button>
          )
        }
      />

      {isEditing && formError && <FormError>{formError}</FormError>}

      <form id="etablissement-form" noValidate onSubmit={handleSave} className="grid grid-cols-1 xl:grid-cols-2 gap-3.5">
        {/* Identification */}
        <Card>
          <CardHead>
            <CardTitle>Identification</CardTitle>
          </CardHead>
          <CardBody className="grid grid-cols-2 gap-y-3.5 gap-x-5">
            {isEditing ? (
              <FormField
                className="col-span-2"
                label="Dénomination / raison sociale"
                required
                hint={ETAB_EXAMPLES.denomination}
                error={errors.denomination}
              >
                <Input
                  id={`${ID_PREFIX}denomination`}
                  value={formData.denomination}
                  onChange={e => handleChange('denomination', e.target.value)}
                  onBlur={() => handleBlur('denomination')}
                  placeholder="Ex. Clinique Saint-Louis"
                  autoFocus
                />
              </FormField>
            ) : (
              <Field className="col-span-2">
                <Label>Dénomination / raison sociale</Label>
                <ReadValue>{formData.denomination}</ReadValue>
              </Field>
            )}

            {isEditing ? (
              <FormField label="Statut juridique" hint="Forme juridique indiquée sur le Kbis">
                <Select
                  id={`${ID_PREFIX}statut_juridique`}
                  value={formData.statut_juridique || ''}
                  onChange={e => handleChange('statut_juridique', e.target.value || null)}
                >
                  <option value="">Sélectionner…</option>
                  {STATUTS_JURIDIQUES.map(statut => (
                    <option key={statut} value={statut}>
                      {statut}
                    </option>
                  ))}
                </Select>
              </FormField>
            ) : (
              <Field>
                <Label>Statut juridique</Label>
                <ReadValue>{formData.statut_juridique}</ReadValue>
              </Field>
            )}

            {isEditing ? (
              <FormField
                label="Numéro SIRET"
                hint={`14 chiffres, espaces acceptés. ${ETAB_EXAMPLES.siret}`}
                error={errors.siret}
              >
                <Input
                  id={`${ID_PREFIX}siret`}
                  value={formData.siret || ''}
                  onChange={e => handleChange('siret', e.target.value.replace(/[^\d\s]/g, '') || null)}
                  onBlur={() => handleBlur('siret')}
                  inputMode="numeric"
                  maxLength={20}
                  placeholder="732 829 320 00074"
                  className="font-mono"
                />
              </FormField>
            ) : (
              <Field>
                <Label>Numéro SIRET</Label>
                <ReadValue mono>{formData.siret ? formatSiret(formData.siret) : null}</ReadValue>
              </Field>
            )}
          </CardBody>
        </Card>

        {/* Coordonnées */}
        <Card>
          <CardHead>
            <CardTitle>Coordonnées</CardTitle>
          </CardHead>
          <CardBody className="grid grid-cols-2 gap-y-3.5 gap-x-5">
            {isEditing ? (
              <FormField label="Téléphone" hint={ETAB_EXAMPLES.telephone} error={errors.telephone}>
                <Input
                  id={`${ID_PREFIX}telephone`}
                  value={formData.telephone || ''}
                  onChange={e => handleChange('telephone', e.target.value || null)}
                  onBlur={() => handleBlur('telephone')}
                  type="tel"
                  inputMode="tel"
                  placeholder="04 72 12 34 56"
                />
              </FormField>
            ) : (
              <Field>
                <Label>Téléphone</Label>
                <ReadValue>{formData.telephone}</ReadValue>
              </Field>
            )}

            {isEditing ? (
              <FormField label="Email" hint={ETAB_EXAMPLES.email} error={errors.email}>
                <Input
                  id={`${ID_PREFIX}email`}
                  value={formData.email || ''}
                  onChange={e => handleChange('email', e.target.value || null)}
                  onBlur={() => handleBlur('email')}
                  type="email"
                  autoComplete="email"
                  placeholder="contact@clinique.fr"
                />
              </FormField>
            ) : (
              <Field>
                <Label>Email</Label>
                <ReadValue>{formData.email}</ReadValue>
              </Field>
            )}

            {isEditing ? (
              <FormField
                className="col-span-2"
                label="Site internet"
                hint={ETAB_EXAMPLES.siteInternet}
                error={errors.site_internet}
              >
                <Input
                  id={`${ID_PREFIX}site_internet`}
                  value={formData.site_internet || ''}
                  onChange={e => handleChange('site_internet', e.target.value || null)}
                  onBlur={() => handleBlur('site_internet')}
                  type="url"
                  placeholder="www.clinique.fr"
                />
              </FormField>
            ) : (
              <Field className="col-span-2">
                <Label>Site internet</Label>
                <ReadValue>{formData.site_internet}</ReadValue>
              </Field>
            )}
          </CardBody>
        </Card>

        {/* Adresse */}
        <Card className="xl:col-span-2">
          <CardHead>
            <CardTitle>Adresse</CardTitle>
          </CardHead>
          <CardBody className="grid grid-cols-2 gap-y-3.5 gap-x-5">
            {isEditing ? (
              <FormField className="col-span-2" label="Adresse" hint={`Numéro et voie. ${ETAB_EXAMPLES.adresse}`}>
                <Input
                  id={`${ID_PREFIX}adresse`}
                  value={formData.adresse || ''}
                  onChange={e => handleChange('adresse', e.target.value || null)}
                  placeholder="12 rue de la République"
                  autoComplete="street-address"
                />
              </FormField>
            ) : (
              <Field className="col-span-2">
                <Label>Adresse</Label>
                <ReadValue>{formData.adresse}</ReadValue>
              </Field>
            )}

            {isEditing ? (
              <FormField label="Code postal" hint={`5 chiffres. ${ETAB_EXAMPLES.codePostal}`} error={errors.code_postal}>
                <Input
                  id={`${ID_PREFIX}code_postal`}
                  value={formData.code_postal || ''}
                  onChange={e => handleChange('code_postal', e.target.value.replace(/[^\d\s]/g, '') || null)}
                  onBlur={() => handleBlur('code_postal')}
                  inputMode="numeric"
                  maxLength={6}
                  placeholder="75015"
                  autoComplete="postal-code"
                  className="font-mono"
                />
              </FormField>
            ) : (
              <Field>
                <Label>Code postal</Label>
                <ReadValue mono>{formData.code_postal}</ReadValue>
              </Field>
            )}

            {isEditing ? (
              <FormField label="Ville" hint={ETAB_EXAMPLES.ville}>
                <Input
                  id={`${ID_PREFIX}ville`}
                  value={formData.ville || ''}
                  onChange={e => handleChange('ville', e.target.value || null)}
                  placeholder="Lyon"
                  autoComplete="address-level2"
                />
              </FormField>
            ) : (
              <Field>
                <Label>Ville</Label>
                <ReadValue>{formData.ville}</ReadValue>
              </Field>
            )}
          </CardBody>
        </Card>

        {/* Bouton invisible : Entrée dans un champ texte soumet le formulaire. */}
        <button type="submit" hidden aria-hidden="true" tabIndex={-1} />

        {/* K-Bis */}
        <Card className="xl:col-span-2">
          <CardHead>
            <CardTitle>Document K-Bis</CardTitle>
          </CardHead>
          <CardBody className="space-y-3.5">
            {/* SIRET en lecture seule : il se modifie dans la carte Identification. */}
            <div className="flex items-center gap-3.5 px-3.5 py-3 bg-surface2 border border-border rounded-lg">
              <div className="text-[12px] font-semibold text-textMuted uppercase tracking-[0.05em] min-w-[60px]">
                SIRET
              </div>
              <div className="flex-1 bg-white border border-borderStrong rounded px-3 py-2 font-mono text-base tracking-[0.08em] font-medium">
                {formData.siret ? (
                  formatSiret(formData.siret)
                ) : (
                  <span className="text-textSoft text-sm tracking-normal font-sans font-normal">
                    Non renseigné — cliquez sur « Modifier » pour le saisir
                  </span>
                )}
              </div>
              {siretValid && <Badge variant="ok">SIRET valide</Badge>}
            </div>

            {/* K-Bis file row */}
            <div className="flex items-center gap-3 px-3.5 py-3 bg-surface2 border border-border rounded-lg">
              <div className="w-9 h-11 rounded bg-white border border-borderStrong grid place-items-center text-danger text-[10px] font-bold tracking-wider">
                PDF
              </div>
              <div className="flex-1">
                <div className="font-semibold text-[13.5px]">
                  {kbisDoc ? kbisDoc.nom_fichier : 'Aucun document'}
                </div>
                <div className="text-textSoft text-[12px] mt-px">
                  {kbisDoc
                    ? `Mis à jour le ${formatDateFr(kbisDoc.uploaded_at)}`
                    : 'Extrait Kbis au format PDF (ex. kbis-2025.pdf).'}
                </div>
              </div>
              {!kbisDoc && (
                <Button
                  size="sm"
                  variant="primary"
                  type="button"
                  onClick={() => pickUploadMutation.mutate(null)}
                  disabled={pickUploadMutation.isPending}
                >
                  {pickUploadMutation.isPending ? 'Chargement…' : 'Charger le PDF'}
                </Button>
              )}
              {kbisDoc && (
                <Button
                  size="sm"
                  variant="default"
                  type="button"
                  onClick={() => pickUploadMutation.mutate(kbisDoc.id)}
                  disabled={pickUploadMutation.isPending}
                >
                  {pickUploadMutation.isPending ? 'Chargement…' : 'Remplacer'}
                </Button>
              )}
              {kbisDoc && (
                <Button
                  size="sm"
                  variant="primary"
                  type="button"
                  onClick={() => {
                    api.document.open(kbisDoc.id).catch(err => {
                      toast.error(getErrorMessage(err, 'Impossible d\'ouvrir le K-Bis'));
                    });
                  }}
                >
                  Ouvrir
                </Button>
              )}
            </div>
          </CardBody>
        </Card>
      </form>
    </div>
  );
}
