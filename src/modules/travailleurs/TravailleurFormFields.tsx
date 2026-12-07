import type { ChangeEvent, ReactNode } from 'react';
import { DateInput, FormField, Input, Select } from '../../components/ui';
import { addMonthsIso, todayIso } from '../../lib/dates';
import { formatNss, normalizePhone, validatePhone } from '../../lib/formats';
import {
  TRAVAILLEUR_FIELD_ORDER,
  travailleurFieldId,
  type TravailleurField,
  type TravailleurFormErrors,
  type TravailleurFormValues,
} from './travailleurForm';

interface TravailleurFormFieldsProps {
  values: TravailleurFormValues;
  errors: TravailleurFormErrors;
  setField: (field: TravailleurField, value: string) => void;
  touch: (field: TravailleurField) => void;
  /** Champs à afficher (dans l'ordre standard). Défaut : tous. */
  fields?: TravailleurField[];
  /** Place le focus sur le nom à l'ouverture. */
  autoFocus?: boolean;
  /** Ajouté à chaque libellé, ex. « (section « Identité ») » dans un bloc de corrections (lot O2). */
  labelSuffix?: string;
}

/**
 * Champs du formulaire travailleur, partagés entre la modale de création et les sections de la fiche (lot O2).
 * Chaque champ affiche un exemple ; les erreurs viennent de `validateTravailleur`.
 */
export default function TravailleurFormFields({
  values,
  errors,
  setField,
  touch,
  fields = TRAVAILLEUR_FIELD_ORDER,
  autoFocus,
  labelSuffix,
}: TravailleurFormFieldsProps) {
  const shown = new Set(fields);
  const l = (libelle: string) => (labelSuffix ? `${libelle} ${labelSuffix}` : libelle);
  // Valeur enregistrée hors de la liste (donnée ancienne ou importée) : affichée telle quelle
  // plutôt qu'un choix vide trompeur ; elle est conservée tant qu'aucune autre n'est choisie.
  const horsListe = (valeur: string, connues: string[]) =>
    valeur && connues.indexOf(valeur) < 0
      ? <option value={valeur} disabled>{`${valeur} (non pris en charge)`}</option>
      : null;
  const text = (f: TravailleurField) => ({
    id: travailleurFieldId(f),
    value: values[f],
    onChange: (e: ChangeEvent<HTMLInputElement | HTMLSelectElement>) => setField(f, e.target.value),
    onBlur: () => touch(f),
  });
  const date = (f: TravailleurField) => ({
    id: travailleurFieldId(f),
    value: values[f],
    onChange: (v: string) => setField(f, v),
    onBlur: () => touch(f),
  });

  const today = todayIso();

  const all: Record<TravailleurField, ReactNode> = {
    nom: (
      <FormField key="nom" label={l("Nom")} required error={errors.nom}>
        <Input {...text('nom')} placeholder="Dupont" autoComplete="off" autoFocus={autoFocus} />
      </FormField>
    ),
    prenom: (
      <FormField key="prenom" label={l("Prénom")} required error={errors.prenom}>
        <Input {...text('prenom')} placeholder="Jean" autoComplete="off" />
      </FormField>
    ),
    sexe: (
      <FormField key="sexe" label={l("Sexe")} error={errors.sexe}>
        <Select {...text('sexe')}>
          <option value="">— Sélectionner —</option>
          {horsListe(values.sexe, ['M', 'F', 'Autre'])}
          <option value="M">Masculin</option>
          <option value="F">Féminin</option>
          <option value="Autre">Autre</option>
        </Select>
      </FormField>
    ),
    dateNaissance: (
      <FormField key="dateNaissance" label={l("Date de naissance")} hint="Jour/mois/année, ex. 15/03/1985" error={errors.dateNaissance}>
        <DateInput {...date('dateNaissance')} placeholder="JJ/MM/AAAA" max={addMonthsIso(today, -14 * 12)} />
      </FormField>
    ),
    lieuNaissance: (
      <FormField key="lieuNaissance" label={l("Lieu de naissance")} error={errors.lieuNaissance}>
        <Input {...text('lieuNaissance')} placeholder="Ex. Lyon" />
      </FormField>
    ),
    paysNaissance: (
      <FormField key="paysNaissance" label={l("Pays de naissance")} error={errors.paysNaissance}>
        <Input {...text('paysNaissance')} placeholder="Ex. France" />
      </FormField>
    ),
    fonction: (
      <FormField key="fonction" label={l("Fonction")} error={errors.fonction}>
        <Select {...text('fonction')}>
          <option value="">— Sélectionner —</option>
          {horsListe(values.fonction, ['Cardiologue', 'Cardiologue_liberal', 'MERM', 'Infirmier'])}
          <option value="Cardiologue">Cardiologue</option>
          <option value="Cardiologue_liberal">Cardiologue libéral</option>
          <option value="MERM">MERM</option>
          <option value="Infirmier">Infirmier</option>
        </Select>
      </FormField>
    ),
    dateDebutActivite: (
      <FormField key="dateDebutActivite" label={l("Date de début d'activité")} hint="Ex. 01/09/2015" error={errors.dateDebutActivite}>
        <DateInput {...date('dateDebutActivite')} placeholder="JJ/MM/AAAA" max={addMonthsIso(today, 12)} />
      </FormField>
    ),
    categorieReglementaire: (
      <FormField key="categorieReglementaire" label={l("Catégorie réglementaire")} hint="A : plus de 6 mSv/an · B : plus de 1 mSv/an" error={errors.categorieReglementaire}>
        <Select {...text('categorieReglementaire')}>
          <option value="">— Sélectionner —</option>
          {horsListe(values.categorieReglementaire, ['A', 'B'])}
          <option value="A">A</option>
          <option value="B">B</option>
        </Select>
      </FormField>
    ),
    numeroAdeliRpps: (
      <FormField key="numeroAdeliRpps" label={l("N° ADELI / RPPS")} hint="ADELI : 9 chiffres · RPPS : 11 chiffres" error={errors.numeroAdeliRpps}>
        <Input {...text('numeroAdeliRpps')} placeholder="Ex. 10001234567" inputMode="numeric" autoComplete="off" />
      </FormField>
    ),
    email: (
      <FormField key="email" label={l("Email")} error={errors.email}>
        <Input {...text('email')} type="email" placeholder="Ex. jean.dupont@clinique.fr" autoComplete="off" />
      </FormField>
    ),
    telephone: (
      <FormField key="telephone" label={l("Téléphone")} error={errors.telephone}>
        <Input
          {...text('telephone')}
          type="tel"
          placeholder="Ex. 06 12 34 56 78"
          onBlur={() => {
            // Mise en forme « 06 12 34 56 78 » dès que le numéro est complet.
            if (values.telephone.trim() && !validatePhone(values.telephone)) setField('telephone', normalizePhone(values.telephone));
            touch('telephone');
          }}
        />
      </FormField>
    ),
    numeroSecuriteSociale: (
      <FormField
        key="numeroSecuriteSociale"
        label={l("N° sécurité sociale")}
        hint="15 chiffres (clé incluse), tels qu'indiqués sur la carte Vitale. Espaces facultatifs."
        error={errors.numeroSecuriteSociale}
      >
        <Input
          {...text('numeroSecuriteSociale')}
          placeholder="Ex. 1 85 03 75 123 456 78"
          autoComplete="off"
          maxLength={25}
          className="font-mono"
          onBlur={() => {
            // Affichage groupé ; les espaces sont retirés à l'envoi.
            if (values.numeroSecuriteSociale.trim()) setField('numeroSecuriteSociale', formatNss(values.numeroSecuriteSociale));
            touch('numeroSecuriteSociale');
          }}
        />
      </FormField>
    ),
    numeroPorteurDosimetriePassive: (
      <FormField
        key="numeroPorteurDosimetriePassive"
        label={l("N° porteur dosimétrie passive")}
        hint="Identifiant porté sur le dosimètre ou communiqué par le laboratoire de dosimétrie"
        error={errors.numeroPorteurDosimetriePassive}
      >
        <Input {...text('numeroPorteurDosimetriePassive')} placeholder="Ex. 123456" autoComplete="off" maxLength={50} className="font-mono" />
      </FormField>
    ),
    numeroDosimetrieOperationnelle: (
      <FormField
        key="numeroDosimetrieOperationnelle"
        label={l("N° dosimétrie opérationnelle")}
        hint="N° attribué au travailleur par l'application de dosimétrie opérationnelle"
        error={errors.numeroDosimetrieOperationnelle}
      >
        <Input {...text('numeroDosimetrieOperationnelle')} placeholder="Ex. 123456" autoComplete="off" maxLength={50} className="font-mono" />
      </FormField>
    ),
    numeroSuiviMedical: (
      <FormField
        key="numeroSuiviMedical"
        label={l("N° suivi médical")}
        hint="N° attribué par le service de santé au travail"
        error={errors.numeroSuiviMedical}
      >
        <Input {...text('numeroSuiviMedical')} placeholder="Ex. SST-2024-0158" autoComplete="off" />
      </FormField>
    ),
  };

  return <>{TRAVAILLEUR_FIELD_ORDER.filter(f => shown.has(f)).map(f => all[f])}</>;
}
