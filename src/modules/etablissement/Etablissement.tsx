import React, { useState } from 'react';
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { Card, CardBody, CardHead, CardTitle } from '../../components/ui/Card';
import { Badge } from '../../components/ui/Badge';
import { PageHead } from '../../components/ui/PageHead';
import { Field, Label, Input, Select, FormField } from '../../components/ui/FormField';
import { DateInput } from '../../components/ui/DateInput';
import { EditionSectionsProvider, SectionEditable, useEditionSections } from '../../components/ui/EditionSection';
import { api } from '../../lib/api';
import { getErrorMessage } from '../../lib/errors';
import { irsnEcheanceParDefaut } from '../../lib/etablissementEcheances';
import { formatSiret, normalizeEmail, normalizePhone, validatePhone, validateSiret } from '../../lib/formats';
import type { Etablissement as EtablissementType } from '../../types/domain';
import {
  ETAB_EXAMPLES,
  ETAB_FIELD_ORDER,
  STATUTS_JURIDIQUES,
  normalizeEtablissement,
  validateEtablissement,
  validateEtablissementField,
  type EtablissementErrors,
  type EtablissementField,
  type EtablissementFormValues,
} from './validation';
import DocumentPdfRow, { etabDocumentsKey } from './DocumentPdfRow';
import SuppressionEtablissementSection from './SuppressionEtablissementSection';
import { useEtablissementId } from '../../context/EtablissementActifContext';
import LogoSection from './LogoSection';
import DelaisAppareilsSection from './DelaisAppareilsSection';
import { EnregistrementSection, InventaireIrsnSection } from './EcheancesSections';
import {
  ECHEANCE_FIELD_ORDER,
  echeancesFromEtablissement,
  irsnEcheanceApresEnvoi,
  normalizeEcheances,
  validateEcheanceField,
  validateEcheances,
  type EcheanceField,
  type EcheancesErrors,
  type EcheancesFormValues,
} from './echeancesValidation';

const ID_PREFIX = 'etab-';

type FormValues = EtablissementFormValues & { site_internet: string | null };

/** Sections éditables en place (lot O) : chacune enregistre ses champs, les autres gardent leur valeur enregistrée. */
export type SectionEtablissement = 'identification' | 'coordonnees' | 'adresse' | 'enregistrement' | 'irsn';

export const SECTIONS_ETABLISSEMENT: Readonly<Record<SectionEtablissement, {
  titre: string;
  champs: readonly (keyof FormValues)[];
  echeances: readonly EcheanceField[];
  premierChamp: string;
}>> = {
  identification: { titre: 'Identification', champs: ['denomination', 'statut_juridique', 'siret'], echeances: [], premierChamp: `${ID_PREFIX}denomination` },
  coordonnees: { titre: 'Coordonnées', champs: ['telephone', 'email', 'site_internet'], echeances: [], premierChamp: `${ID_PREFIX}telephone` },
  adresse: { titre: 'Adresse', champs: ['adresse', 'code_postal', 'ville'], echeances: [], premierChamp: `${ID_PREFIX}adresse` },
  enregistrement: { titre: "Numéro d'enregistrement", champs: [], echeances: ['numero_enregistrement', 'enregistrement_date_echeance'], premierChamp: `${ID_PREFIX}numero_enregistrement` },
  irsn: { titre: 'Inventaire IRSN', champs: [], echeances: ['irsn_date_envoi', 'irsn_date_echeance'], premierChamp: `${ID_PREFIX}irsn_date_envoi` },
};

const estSectionEtablissement = (id: string | null): id is SectionEtablissement =>
  id !== null && Object.prototype.hasOwnProperty.call(SECTIONS_ETABLISSEMENT, id);

/** Champs d'identité à corriger avant l'envoi (le statut juridique est contrôlé par le backend : liste fermée). */
type ChampCorrigeable = EtablissementField | 'statut_juridique';
type ErreursFiche = EtablissementErrors & { statut_juridique?: string };

const MSG_CHAMPS_A_CORRIGER = 'Certains champs sont à corriger : voir les messages en rouge sous les champs.';
const STATUT_MSG = 'Statut juridique non pris en charge : choisissez une valeur de la liste.';

/** Statut enregistré hors de la liste (donnée ancienne, restaurée ou importée) : refusé par `etablissement_update`. */
export const statutInvalide = (s: string | null | undefined): boolean => {
  const t = (s ?? '').trim();
  return t !== '' && STATUTS_JURIDIQUES.indexOf(t) < 0;
};

/** Section qui contient un champ (identité ou échéance). */
const sectionDuChamp = (f: ChampCorrigeable | EcheanceField): SectionEtablissement =>
  (Object.keys(SECTIONS_ETABLISSEMENT) as SectionEtablissement[]).find(s =>
    (SECTIONS_ETABLISSEMENT[s].champs as readonly string[]).indexOf(f) >= 0
    || (SECTIONS_ETABLISSEMENT[s].echeances as readonly string[]).indexOf(f) >= 0,
  ) as SectionEtablissement;

/**
 * Valeurs ENREGISTRÉES invalides hors de la section ouverte (donnée ancienne, restaurée ou
 * importée) : `etablissement_update` valide toute la fiche et refuserait l'enregistrement.
 * Ces champs sont proposés à la correction dans la section ouverte et partent avec elle : on
 * n'est jamais bloqué, même quand plusieurs sections ont une valeur invalide.
 */
export function champsACorrigerAilleurs(
  e: EtablissementType,
  section: SectionEtablissement,
): { champs: ChampCorrigeable[]; echeances: EcheanceField[] } {
  const errs = validateEtablissement(fromEtablissement(e));
  const echErrs = validateEcheances(echeancesFromEtablissement(e));
  const { champs, echeances } = SECTIONS_ETABLISSEMENT[section];
  const aCorriger: ChampCorrigeable[] = ETAB_FIELD_ORDER.filter(f => errs[f] && champs.indexOf(f) < 0);
  if (statutInvalide(e.statut_juridique) && champs.indexOf('statut_juridique') < 0) aCorriger.unshift('statut_juridique');
  const ech = ECHEANCE_FIELD_ORDER.filter(f => echErrs[f] && echeances.indexOf(f) < 0);
  // Date d'envoi IRSN à corriger : l'échéance (pré-remplie à envoi + 1 an, contrôlée par rapport
  // à l'envoi) l'accompagne, sinon elle resterait cachée, non enregistrée ou refusée par le backend.
  if (ech.indexOf('irsn_date_envoi') >= 0 && ech.indexOf('irsn_date_echeance') < 0 && echeances.indexOf('irsn_date_echeance') < 0) {
    ech.push('irsn_date_echeance');
  }
  return { champs: aCorriger, echeances: ech };
}

/** Focus sur le premier champ en erreur dans l'ordre de la page (champs de la section avant le bloc de corrections). */
function focusPremiereErreur(champs: string[]) {
  let premier: HTMLElement | null = null;
  for (const f of champs) {
    const el = document.getElementById(`${ID_PREFIX}${f}`);
    if (!el) continue;
    if (!premier || (premier.compareDocumentPosition(el) & 2) !== 0) premier = el; // 2 = el précède premier
  }
  premier?.focus();
}

const LIBELLES_CORRECTION: Record<ChampCorrigeable | EcheanceField, string> = {
  denomination: 'Dénomination / raison sociale',
  statut_juridique: 'Statut juridique',
  siret: 'Numéro SIRET',
  telephone: 'Téléphone',
  email: 'Email',
  site_internet: 'Site internet',
  code_postal: 'Code postal',
  numero_enregistrement: "Numéro d'enregistrement",
  enregistrement_date_echeance: "Date d'échéance du numéro d'enregistrement",
  irsn_date_envoi: "Date d'envoi de l'inventaire IRSN",
  irsn_date_echeance: "Date d'échéance de l'inventaire IRSN",
};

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

// Valeur longue sans espace (e-mail, site internet) : retour à la ligne dans la case
// (`overflow-wrap: break-word` + `min-width: 0`, Safari 13 ; `anywhere` n'existe qu'à partir de Safari 15.4).
function ReadValue({ children, mono }: { children: React.ReactNode; mono?: boolean }) {
  return (
    <div className={`min-w-0 break-words px-3 py-2 bg-surface2 border border-border rounded text-sm text-text${mono ? ' font-mono' : ''}`}>
      {children || '—'}
    </div>
  );
}

export default function Etablissement() {
  return (
    <EditionSectionsProvider>
      <EtablissementPage />
    </EditionSectionsProvider>
  );
}

function EtablissementPage() {
  const queryClient = useQueryClient();
  const etablissementId = useEtablissementId();
  const { active, terminer } = useEditionSections();
  const sectionActive = estSectionEtablissement(active) ? active : null;
  const [errors, setErrors] = useState<ErreursFiche>({});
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
  const [echeances, setEcheances] = useState<EcheancesFormValues>(echeancesFromEtablissement(null));
  const [echeanceErrors, setEcheanceErrors] = useState<EcheancesErrors>({});
  // Valeurs à jour sans attendre le rendu : DateInput appelle onChange (date normalisée) puis onBlur
  // dans le même événement, la validation au blur doit voir la nouvelle valeur.
  const echeancesRef = React.useRef(echeances);
  // Dernière date d'envoi IRSN complète : sert à savoir si l'échéance vaut encore sa valeur par défaut
  // (pendant la saisie, la valeur précédente est une date partielle).
  const dernierEnvoiIrsnRef = React.useRef('');
  const resetEcheances = (e: EtablissementType | null | undefined) => {
    const v = echeancesFromEtablissement(e);
    echeancesRef.current = v;
    dernierEnvoiIrsnRef.current = v.irsn_date_envoi;
    setEcheances(v);
  };

  const { data: etablissement, isLoading, dataUpdatedAt } = useQuery({
    queryKey: ['etablissement', etablissementId],
    queryFn: () => api.etablissement.get(etablissementId),
    staleTime: 5 * 60 * 1000,
  });

  // Documents joints : K-Bis, numéro d'enregistrement, inventaire IRSN (le plus récent de chaque type).
  const { data: etabDocs = [] } = useQuery({
    queryKey: etabDocumentsKey(etablissementId),
    queryFn: () => api.document.listForEntity('etablissement', etablissementId),
    enabled: !!etablissement,
  });
  const docOf = (type: string) => (etabDocs ?? []).find(d => d.type_document === type) ?? null;

  // La saisie repart des valeurs enregistrées à chaque ouverture (ou fermeture) d'une section,
  // et suit les données rechargées hors édition ; pendant l'édition, un rechargement ne l'efface pas.
  const sectionPrecedente = React.useRef<SectionEtablissement | null>(null);
  React.useEffect(() => {
    if (!etablissement) return;
    if (sectionActive === null || sectionActive !== sectionPrecedente.current) {
      setFormData(fromEtablissement(etablissement));
      resetEcheances(etablissement);
      setErrors({});
      setEcheanceErrors({});
      setFormError(null);
    }
    sectionPrecedente.current = sectionActive;
  }, [etablissement, sectionActive]);

  // Heure du dernier enregistrement réussi : une charge utile ne part jamais de données
  // chargées avant lui (rechargement échoué), sinon elle effacerait la section enregistrée.
  const enregistreA = React.useRef(0);

  const updateMutation = useMutation({
    mutationFn: async ({ values, ech }: { section: SectionEtablissement; values: FormValues; ech: EcheancesFormValues }) => {
      // Une seule commande, une seule transaction : la fiche n'est jamais enregistrée à moitié.
      // Les champs des autres sections gardent leur valeur enregistrée (saisie remise à zéro à l'ouverture).
      await api.etablissement.update({
        id: etablissementId,
        denomination: values.denomination,
        statutJuridique: values.statut_juridique,
        siret: values.siret,
        adresse: values.adresse,
        codePostal: values.code_postal,
        ville: values.ville,
        telephone: values.telephone,
        email: values.email,
        siteInternet: values.site_internet,
        echeances: normalizeEcheances(ech),
      });
      enregistreA.current = Date.now();
    },
    onSuccess: async (_r, { section }) => {
      // Attendre le rechargement : sinon le formulaire repart des anciennes valeurs en cache.
      await queryClient.invalidateQueries({ queryKey: ['etablissement'] });
      // Nom affiché par le sélecteur d'établissement (lot T).
      void queryClient.invalidateQueries({ queryKey: ['etablissements'] });
      setFormError(null);
      terminer(section);
      toast.success('Établissement mis à jour avec succès');
    },
    onError: err => {
      const msg = getErrorMessage(err, 'Impossible d\'enregistrer l\'établissement');
      setFormError(msg);
      toast.error(msg);
    },
  });

  // Le message « champs à corriger » disparaît dès que plus aucune erreur n'est affichée.
  React.useEffect(() => {
    if (formError === MSG_CHAMPS_A_CORRIGER && !Object.values(errors).some(Boolean) && !Object.values(echeanceErrors).some(Boolean)) setFormError(null);
  }, [formError, errors, echeanceErrors]);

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

  const handleEcheanceChange = (field: EcheanceField, value: string) => {
    const prev = echeancesRef.current;
    let next = { ...prev, [field]: value };
    // Échéance IRSN pré-remplie à date d'envoi + 1 an (tant qu'elle n'a pas été modifiée à la main).
    if (field === 'irsn_date_envoi') {
      next = { ...next, irsn_date_echeance: irsnEcheanceApresEnvoi(dernierEnvoiIrsnRef.current, value, prev.irsn_date_echeance) };
      // Seule une date d'envoi qui produit une échéance par défaut sert de référence : une année
      // hors 1900–2200 (refusée) laisserait sinon l'échéance figée sur une valeur que l'on croirait saisie.
      if (irsnEcheanceParDefaut(value)) dernierEnvoiIrsnRef.current = value;
    }
    echeancesRef.current = next;
    setEcheances(next);
    // Erreurs déjà affichées : mises à jour dès la correction (l'échéance IRSN dépend de l'envoi).
    setEcheanceErrors(prev => {
      const upd: EcheancesErrors = { ...prev };
      for (const f of ECHEANCE_FIELD_ORDER) {
        if (prev[f]) upd[f] = validateEcheanceField(f, next) ?? undefined;
      }
      return upd;
    });
  };

  const handleEcheanceBlur = (field: EcheanceField) => {
    const msg = validateEcheanceField(field, echeancesRef.current);
    setEcheanceErrors(prev => ({ ...prev, [field]: msg ?? undefined }));
  };

  // Annulation : l'effet de remise à zéro s'exécute quand la section se ferme.
  const handleCancel = () => {
    setFormError(null);
  };

  /**
   * Enregistre la section ouverte : charge utile = valeurs enregistrées (dernier chargement)
   * + champs de la section ouverte seulement ; une saisie d'une autre section ne part jamais.
   */
  const handleSave = (section: SectionEtablissement) => {
    if (!etablissement) return;
    // Données d'avant le dernier enregistrement, ou invalidées (import, restauration…) sans
    // rechargement réussi : rechargées d'abord, jamais de valeur périmée envoyée.
    if (dataUpdatedAt < enregistreA.current || queryClient.getQueryState(['etablissement', etablissementId])?.isInvalidated) {
      setFormError("Les données de l'établissement n'ont pas pu être rechargées (ou sont en cours de rechargement). Réessayez dans un instant.");
      void queryClient.invalidateQueries({ queryKey: ['etablissement'] });
      return;
    }
    // Champs de la section + valeurs enregistrées invalides d'autres sections, corrigées ici.
    const corrections = champsACorrigerAilleurs(etablissement, section);
    const champs: readonly (keyof FormValues)[] = [...SECTIONS_ETABLISSEMENT[section].champs, ...corrections.champs];
    const champsEch: readonly EcheanceField[] = [...SECTIONS_ETABLISSEMENT[section].echeances, ...corrections.echeances];
    let valeurs: FormValues = fromEtablissement(etablissement);
    for (const f of champs) valeurs = { ...valeurs, [f]: formData[f] };
    const ech: EcheancesFormValues = { ...echeancesFromEtablissement(etablissement) };
    for (const f of champsEch) ech[f] = echeancesRef.current[f];

    const toutes = validateEtablissement(valeurs);
    const toutesEch = validateEcheances(ech);
    const errs: ErreursFiche = {};
    if (champs.indexOf('statut_juridique') >= 0 && statutInvalide(valeurs.statut_juridique)) errs.statut_juridique = STATUT_MSG;
    for (const f of ETAB_FIELD_ORDER) if (champs.indexOf(f) >= 0 && toutes[f]) errs[f] = toutes[f];
    const echErrs: EcheancesErrors = {};
    for (const f of ECHEANCE_FIELD_ORDER) if (champsEch.indexOf(f) >= 0 && toutesEch[f]) echErrs[f] = toutesEch[f];
    setErrors(errs);
    setEcheanceErrors(echErrs);
    if (Object.keys(errs).length > 0 || Object.keys(echErrs).length > 0) {
      setFormError(MSG_CHAMPS_A_CORRIGER);
      focusPremiereErreur([...Object.keys(errs), ...Object.keys(echErrs)].filter(f => (errs as Record<string, string | undefined>)[f] || (echErrs as Record<string, string | undefined>)[f]));
      return;
    }
    setFormError(null);
    updateMutation.mutate({ section, values: normalizeEtablissement(valeurs), ech });
  };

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

  // Lecture : valeurs enregistrées (jamais la saisie d'une section abandonnée).
  const saved = fromEtablissement(etablissement);
  const savedNorm = normalizeEtablissement(saved);
  const savedEch = normalizeEcheances(echeancesFromEtablissement(etablissement));
  const formNorm = normalizeEtablissement(formData);
  const echNorm = normalizeEcheances(echeances);
  const corrections = sectionActive ? champsACorrigerAilleurs(etablissement, sectionActive) : { champs: [], echeances: [] };
  const modifie = (section: SectionEtablissement) =>
    sectionActive === section && (
      [...SECTIONS_ETABLISSEMENT[section].champs, ...corrections.champs].some(f => (formNorm[f] ?? null) !== (savedNorm[f] ?? null))
      || [...SECTIONS_ETABLISSEMENT[section].echeances, ...corrections.echeances].some(f => echNorm[cleEcheance[f]] !== savedEch[cleEcheance[f]])
    );
  const edition = (section: SectionEtablissement) => sectionActive === section;

  // Champs d'autres sections à corriger (valeur enregistrée invalide), dans la section ouverte.
  const blocCorrections = (section: SectionEtablissement) => {
    if (!edition(section) || corrections.champs.length + corrections.echeances.length === 0) return null;
    const suffixe = (f: ChampCorrigeable | EcheanceField) => `${LIBELLES_CORRECTION[f]} (section « ${SECTIONS_ETABLISSEMENT[sectionDuChamp(f)].titre} »)`;
    return (
      <div role="group" aria-labelledby="etab-corrections-titre" className="p-3 rounded border border-warnBorder bg-warnBg space-y-3.5">
        <p id="etab-corrections-titre" className="text-sm text-warn leading-snug">
          Valeurs enregistrées à corriger dans d'autres sections : elles empêchent l'enregistrement et partiront avec cette section.
        </p>
        {corrections.champs.map(f => f === 'statut_juridique' ? (
          <FormField key={f} label={suffixe(f)} error={errors.statut_juridique}>
            <SelectStatut id={`${ID_PREFIX}${f}`} value={formData.statut_juridique} onChange={v => handleChange('statut_juridique', v)} />
          </FormField>
        ) : (
          <FormField key={f} label={suffixe(f)} error={errors[f]}>
            <Input
              id={`${ID_PREFIX}${f}`}
              value={(f === 'denomination' ? formData.denomination : formData[f]) || ''}
              onChange={e => {
                const v = f === 'siret' || f === 'code_postal' ? e.target.value.replace(/[^\d\s]/g, '') : e.target.value;
                handleChange(f, f === 'denomination' ? v : v || null);
              }}
              onBlur={() => handleBlur(f)}
            />
          </FormField>
        ))}
        {corrections.echeances.map(f => (
          <FormField key={f} label={suffixe(f)} error={echeanceErrors[f]}>
            {f === 'numero_enregistrement' ? (
              <Input
                id={`${ID_PREFIX}${f}`}
                value={echeances[f]}
                onChange={e => handleEcheanceChange(f, e.target.value)}
                onBlur={() => handleEcheanceBlur(f)}
                className="font-mono"
              />
            ) : (
              <DateInput
                id={`${ID_PREFIX}${f}`}
                value={echeances[f]}
                onChange={v => handleEcheanceChange(f, v)}
                onBlur={() => handleEcheanceBlur(f)}
              />
            )}
          </FormField>
        ))}
      </div>
    );
  };
  const propsSection = (section: SectionEtablissement) => ({
    id: section,
    titre: SECTIONS_ETABLISSEMENT[section].titre,
    premierChamp: SECTIONS_ETABLISSEMENT[section].premierChamp,
    modifie: modifie(section),
    enCours: updateMutation.isPending,
    erreur: edition(section) ? formError : null,
    onAnnuler: handleCancel,
    onEnregistrer: () => handleSave(section),
  });

  const siretValid = !!saved.siret && validateSiret(saved.siret) === null;

  return (
    <div className="space-y-4">
      <PageHead
        title="Établissement"
        sub="Informations administratives et documents réglementaires"
      />

      <div className="grid grid-cols-1 xl:grid-cols-2 gap-3.5">
        {/* Identification */}
        <SectionEditable {...propsSection('identification')}>
          <div className="grid grid-cols-2 gap-y-3.5 gap-x-5">
            {edition('identification') ? (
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
                />
              </FormField>
            ) : (
              <Field className="col-span-2">
                <Label>Dénomination / raison sociale</Label>
                <ReadValue>{saved.denomination}</ReadValue>
              </Field>
            )}

            {edition('identification') ? (
              <FormField label="Statut juridique" hint="Forme juridique indiquée sur le Kbis" error={errors.statut_juridique}>
                <SelectStatut
                  id={`${ID_PREFIX}statut_juridique`}
                  value={formData.statut_juridique}
                  onChange={v => handleChange('statut_juridique', v)}
                />
              </FormField>
            ) : (
              <Field>
                <Label>Statut juridique</Label>
                <ReadValue>{saved.statut_juridique}</ReadValue>
              </Field>
            )}

            {edition('identification') ? (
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
                <ReadValue mono>{saved.siret}</ReadValue>
              </Field>
            )}
          </div>
          {blocCorrections('identification')}
        </SectionEditable>

        {/* Coordonnées */}
        <SectionEditable {...propsSection('coordonnees')}>
          <div className="grid grid-cols-2 gap-y-3.5 gap-x-5">
            {edition('coordonnees') ? (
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
                <ReadValue>{saved.telephone}</ReadValue>
              </Field>
            )}

            {edition('coordonnees') ? (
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
                <ReadValue>{saved.email}</ReadValue>
              </Field>
            )}

            {edition('coordonnees') ? (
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
                <ReadValue>{saved.site_internet}</ReadValue>
              </Field>
            )}
          </div>
          {blocCorrections('coordonnees')}
        </SectionEditable>

        {/* Adresse */}
        <SectionEditable {...propsSection('adresse')} className="xl:col-span-2">
          <div className="grid grid-cols-2 gap-y-3.5 gap-x-5">
            {edition('adresse') ? (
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
                <ReadValue>{saved.adresse}</ReadValue>
              </Field>
            )}

            {edition('adresse') ? (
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
                <ReadValue mono>{saved.code_postal}</ReadValue>
              </Field>
            )}

            {edition('adresse') ? (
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
                <ReadValue>{saved.ville}</ReadValue>
              </Field>
            )}
          </div>
          {blocCorrections('adresse')}
        </SectionEditable>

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
                {saved.siret ? (
                  saved.siret
                ) : (
                  <span className="text-textSoft text-sm tracking-normal font-sans font-normal">
                    Non renseigné — à saisir dans la section « Identification » (bouton « Modifier »)
                  </span>
                )}
              </div>
              {siretValid && <Badge variant="ok">SIRET valide</Badge>}
            </div>

            <DocumentPdfRow
              doc={docOf('kbis')}
              typeDocument="kbis"
              emptyHint="Extrait Kbis au format PDF (ex. kbis-2025.pdf)."
              successMessage="K-Bis enregistré"
              uploadErrorMessage="Impossible de charger le K-Bis (un fichier PDF est attendu)"
              openErrorMessage="Impossible d'ouvrir le K-Bis"
              ariaLabel="K-Bis"
            />
          </CardBody>
        </Card>

        <LogoSection etablissementId={etablissement.id} />

        <DelaisAppareilsSection />

        {/* Numéro d'enregistrement et inventaire IRSN (rappels : 6 mois / 1 mois avant l'échéance) */}
        <EnregistrementSection
          etablissement={etablissement}
          section={propsSection('enregistrement')}
          corrections={blocCorrections('enregistrement')}
          values={echeances}
          errors={echeanceErrors}
          onChange={handleEcheanceChange}
          onBlur={handleEcheanceBlur}
          doc={docOf('enregistrement')}
        />
        <InventaireIrsnSection
          etablissement={etablissement}
          section={propsSection('irsn')}
          corrections={blocCorrections('irsn')}
          values={echeances}
          errors={echeanceErrors}
          onChange={handleEcheanceChange}
          onBlur={handleEcheanceBlur}
          doc={docOf('inventaire_irsn')}
        />

        <SuppressionEtablissementSection etablissement={etablissement} />
      </div>
    </div>
  );
}

/**
 * Liste des statuts juridiques. Un statut enregistré hors liste reste affiché (option
 * désactivée) au lieu d'un « Sélectionner… » trompeur : il est à remplacer avant d'enregistrer.
 */
function SelectStatut({ id, value, onChange }: { id: string; value: string | null; onChange: (v: string | null) => void }) {
  const horsListe = statutInvalide(value);
  return (
    <Select id={id} value={value || ''} onChange={e => onChange(e.target.value || null)}>
      <option value="">Sélectionner…</option>
      {horsListe && (
        <option value={value as string} disabled>
          {`${value} (non pris en charge)`}
        </option>
      )}
      {STATUTS_JURIDIQUES.map(statut => (
        <option key={statut} value={statut}>
          {statut}
        </option>
      ))}
    </Select>
  );
}

/** Champ du formulaire → clé de `normalizeEcheances` (comparaison avec les valeurs enregistrées). */
const cleEcheance: Record<EcheanceField, keyof ReturnType<typeof normalizeEcheances>> = {
  numero_enregistrement: 'numeroEnregistrement',
  enregistrement_date_echeance: 'enregistrementDateEcheance',
  irsn_date_envoi: 'irsnDateEnvoi',
  irsn_date_echeance: 'irsnDateEcheance',
};
