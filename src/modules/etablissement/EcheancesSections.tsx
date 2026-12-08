import React from 'react';
import { Badge } from '../../components/ui/Badge';
import { DateInput } from '../../components/ui/DateInput';
import { Field, FormField, Input, Label } from '../../components/ui/FormField';
import { SectionEditable, useEditionSections } from '../../components/ui/EditionSection';
import { formatDateFr } from '../../lib/dates';
import {
  ALERTE_MOIS_ENREGISTREMENT,
  ALERTE_MOIS_IRSN,
  ETAB_STATUS_LABELS,
  etablissementEcheances,
  type EtabEcheanceType,
} from '../../lib/etablissementEcheances';
import { relativeDayLabel } from '../../lib/relativeDays';
import { statusToBadgeVariant } from '../../lib/status';
import type { Document, Etablissement } from '../../types/domain';
import DocumentPdfRow from './DocumentPdfRow';
import {
  NUMERO_ENREGISTREMENT_MAX,
  type EcheanceField,
  type EcheancesErrors,
  type EcheancesFormValues,
} from './echeancesValidation';

export const ECHEANCE_ID_PREFIX = 'etab-';

/** Propriétés de la carte éditable en place (voir SectionEditable). */
export interface SectionEditableEtab {
  id: string;
  titre: string;
  premierChamp: string;
  modifie: boolean;
  enCours: boolean;
  erreur: string | null;
  onAnnuler: () => void;
  onEnregistrer: () => void;
}

interface SectionProps {
  /** Établissement enregistré : le statut affiché est celui des données sauvegardées. */
  etablissement: Etablissement;
  section: SectionEditableEtab;
  values: EcheancesFormValues;
  errors: EcheancesErrors;
  onChange: (field: EcheanceField, value: string) => void;
  onBlur: (field: EcheanceField) => void;
  doc: Document | null;
  /** Valeurs enregistrées d'autres sections à corriger (en édition seulement). */
  corrections?: React.ReactNode;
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

function useEnEdition(id: string): boolean {
  return useEditionSections().active === id;
}

/** Statut de l'échéance (« À jour », « À prévoir », « Échu », « Non renseigné ») et rappel. */
function EcheanceStatut({ etablissement, type, rappel, isEditing }: { etablissement: Etablissement; type: EtabEcheanceType; rappel: string; isEditing: boolean }) {
  const e = etablissementEcheances(etablissement).find(x => x.type === type);
  if (!e) return null;
  const rel = relativeDayLabel(e.deadline);
  return (
    <div className="flex items-center gap-2.5 px-3.5 py-2.5 bg-surface2 border border-border rounded-lg" data-testid={`statut-${type}`} role="status">
      {isEditing && <span className="sr-only">Échéance enregistrée : </span>}
      <Badge variant={statusToBadgeVariant[e.status]}>{ETAB_STATUS_LABELS[e.status]}</Badge>
      <div className="text-[12.5px] text-textMuted">
        {e.deadline ? (
          <>
            Échéance le <span className="font-mono tabular-nums text-text">{formatDateFr(e.deadline)}</span>
            {rel && <> ({rel})</>} · {rappel}
          </>
        ) : (
          <>Date d'échéance non renseignée · {rappel}</>
        )}
      </div>
    </div>
  );
}

export function EnregistrementSection({ etablissement, section, values, errors, onChange, onBlur, doc, corrections }: SectionProps) {
  const isEditing = useEnEdition(section.id);
  return (
    <SectionEditable
      {...section}
      apres={
        <>
          <EcheanceStatut
            isEditing={isEditing}
            etablissement={etablissement}
            type="enregistrement"
            rappel={`rappel ${ALERTE_MOIS_ENREGISTREMENT} mois avant`}
          />
          <DocumentPdfRow
            doc={doc}
            typeDocument="enregistrement"
            emptyHint="Décision ou récépissé d'enregistrement au format PDF (ex. enregistrement-2024.pdf)."
            successMessage="Document d'enregistrement enregistré"
            uploadErrorMessage="Impossible de charger le document d'enregistrement (un fichier PDF est attendu)"
            openErrorMessage="Impossible d'ouvrir le document d'enregistrement"
            ariaLabel="numéro d'enregistrement"
          />
        </>
      }
    >
        <div className="grid grid-cols-2 gap-y-3.5 gap-x-5">
          {isEditing ? (
            <FormField
              label="Numéro d'enregistrement"
              hint="Tel qu'indiqué sur la décision d'enregistrement. Ex. CODEP-LYO-2024-012345"
              error={errors.numero_enregistrement}
            >
              <Input
                id={`${ECHEANCE_ID_PREFIX}numero_enregistrement`}
                value={values.numero_enregistrement}
                onChange={e => onChange('numero_enregistrement', e.target.value)}
                onBlur={() => onBlur('numero_enregistrement')}
                maxLength={NUMERO_ENREGISTREMENT_MAX}
                placeholder="CODEP-LYO-2024-012345"
                className="font-mono"
              />
            </FormField>
          ) : (
            <Field>
              <Label>Numéro d'enregistrement</Label>
              <ReadValue mono>{etablissement.numero_enregistrement}</ReadValue>
            </Field>
          )}
          {isEditing ? (
            <FormField
              label="Date d'échéance"
              hint={`JJ/MM/AAAA. Rappel ${ALERTE_MOIS_ENREGISTREMENT} mois avant.`}
              error={errors.enregistrement_date_echeance}
            >
              <DateInput
                id={`${ECHEANCE_ID_PREFIX}enregistrement_date_echeance`}
                value={values.enregistrement_date_echeance}
                onChange={v => onChange('enregistrement_date_echeance', v)}
                onBlur={() => onBlur('enregistrement_date_echeance')}
              />
            </FormField>
          ) : (
            <Field>
              <Label>Date d'échéance</Label>
              <ReadValue mono>{formatDateFr(etablissement.enregistrement_date_echeance, '')}</ReadValue>
            </Field>
          )}
        </div>
        {corrections}
    </SectionEditable>
  );
}

export function InventaireIrsnSection({ etablissement, section, values, errors, onChange, onBlur, doc, corrections }: SectionProps) {
  const isEditing = useEnEdition(section.id);
  return (
    <SectionEditable
      {...section}
      apres={
        <>
          <EcheanceStatut
            isEditing={isEditing}
            etablissement={etablissement}
            type="inventaire_irsn"
            rappel={`rappel ${ALERTE_MOIS_IRSN} mois avant`}
          />
          <DocumentPdfRow
            doc={doc}
            typeDocument="inventaire_irsn"
            emptyHint="Inventaire IRSN envoyé, au format PDF (ex. inventaire-irsn-2026.pdf)."
            successMessage="Inventaire IRSN enregistré"
            uploadErrorMessage="Impossible de charger l'inventaire IRSN (un fichier PDF est attendu)"
            openErrorMessage="Impossible d'ouvrir l'inventaire IRSN"
            ariaLabel="inventaire IRSN"
          />
        </>
      }
    >
        <div className="grid grid-cols-2 gap-y-3.5 gap-x-5">
          {isEditing ? (
            <FormField label="Date d'envoi" hint="JJ/MM/AAAA. Ex. 15/01/2026" error={errors.irsn_date_envoi}>
              <DateInput
                id={`${ECHEANCE_ID_PREFIX}irsn_date_envoi`}
                value={values.irsn_date_envoi}
                onChange={v => onChange('irsn_date_envoi', v)}
                onBlur={() => onBlur('irsn_date_envoi')}
              />
            </FormField>
          ) : (
            <Field>
              <Label>Date d'envoi</Label>
              <ReadValue mono>{formatDateFr(etablissement.irsn_date_envoi, '')}</ReadValue>
            </Field>
          )}
          {isEditing ? (
            <FormField
              label="Date d'échéance"
              hint={`Par défaut : date d'envoi + 1 an, modifiable. Rappel ${ALERTE_MOIS_IRSN} mois avant.`}
              error={errors.irsn_date_echeance}
            >
              <DateInput
                id={`${ECHEANCE_ID_PREFIX}irsn_date_echeance`}
                value={values.irsn_date_echeance}
                onChange={v => onChange('irsn_date_echeance', v)}
                onBlur={() => onBlur('irsn_date_echeance')}
              />
            </FormField>
          ) : (
            <Field>
              <Label>Date d'échéance</Label>
              <ReadValue mono>{formatDateFr(etablissement.irsn_date_echeance, '')}</ReadValue>
            </Field>
          )}
        </div>
        {corrections}
    </SectionEditable>
  );
}
