// Onglet « Données personnelles » de la fiche travailleur. Lot O2 : chaque carte se modifie en
// place (« Modifier » dans son en-tête), une à la fois, comme la fiche établissement (lot O).
// Même commande (`travailleur_update`, toute la fiche), mêmes contrôles que l'ancienne fenêtre
// « Modifier le travailleur » ; les autres cartes gardent leurs valeurs enregistrées.
import type { ReactNode } from 'react';
import type { QueryKey } from '@tanstack/react-query';
import { useQueryClient } from '@tanstack/react-query';
import type { Travailleur } from '../../types/domain';
import { ReadField } from '../../components/ui/ReadField';
import { SectionEditable } from '../../components/ui/EditionSection';
import { BlocCorrections } from '../../components/ui/BlocCorrections';
import { useEditionFiche, type DefinitionSection } from '../../components/ui/useEditionFiche';
import { api } from '../../lib/api';
import { fonctionLabel } from '../../lib/labels';
import { formatDateFr } from '../../lib/dates';
import { formatNss } from '../../lib/formats';
import TravailleurFormFields from './TravailleurFormFields';
import {
  TRAVAILLEUR_FIELD_ORDER,
  normalizeTravailleur,
  travailleurFieldId,
  travailleurToValues,
  validateTravailleur,
  type TravailleurField,
} from './travailleurForm';

export type SectionTravailleur = 'identite' | 'activite' | 'coordonnees' | 'suivi';

export const SECTIONS_TRAVAILLEUR: Readonly<Record<SectionTravailleur, DefinitionSection<TravailleurField>>> = {
  identite: {
    titre: 'Identité',
    champs: ['nom', 'prenom', 'sexe', 'dateNaissance', 'lieuNaissance', 'paysNaissance'],
    premierChamp: travailleurFieldId('nom'),
  },
  activite: {
    titre: 'Activité professionnelle',
    champs: ['fonction', 'dateDebutActivite', 'categorieReglementaire', 'numeroAdeliRpps'],
    premierChamp: travailleurFieldId('fonction'),
  },
  coordonnees: {
    titre: 'Coordonnées',
    champs: ['email', 'telephone'],
    premierChamp: travailleurFieldId('email'),
  },
  suivi: {
    titre: 'Suivi réglementaire',
    champs: ['numeroSecuriteSociale', 'numeroPorteurDosimetriePassive', 'numeroDosimetrieOperationnelle', 'numeroSuiviMedical'],
    premierChamp: travailleurFieldId('numeroSecuriteSociale'),
  },
};

const sectionDuChamp = (f: TravailleurField): SectionTravailleur =>
  (Object.keys(SECTIONS_TRAVAILLEUR) as SectionTravailleur[]).find(s => SECTIONS_TRAVAILLEUR[s].champs.indexOf(f) >= 0) as SectionTravailleur;

interface DonneesPersonnellesTabProps {
  travailleur: Travailleur;
  /** `dataUpdatedAt` et clé de la requête de la fiche (jamais d'envoi depuis un cache périmé). */
  dataUpdatedAt: number;
  cle: QueryKey;
}

export default function DonneesPersonnellesTab({ travailleur, dataUpdatedAt, cle }: DonneesPersonnellesTabProps) {
  const qc = useQueryClient();
  const fiche = useEditionFiche<Travailleur, ReturnType<typeof travailleurToValues>, TravailleurField, SectionTravailleur>({
    donnees: travailleur,
    dataUpdatedAt,
    cle,
    versValeurs: travailleurToValues,
    sections: SECTIONS_TRAVAILLEUR,
    ordre: TRAVAILLEUR_FIELD_ORDER,
    valider: v => validateTravailleur(v),
    normaliser: normalizeTravailleur,
    // Même appel que l'ancienne fenêtre « Modifier le travailleur » (fiche complète).
    enregistrer: v => api.travailleur.update({
      id: travailleur.id,
      etablissementId: travailleur.etablissement_id,
      ...normalizeTravailleur(v),
    }),
    apresEnregistrement: () => Promise.all([
      qc.invalidateQueries({ queryKey: cle }),
      // L'onglet Habilitation lit le travailleur sous l'id numérique (numéros de dosimétrie).
      qc.invalidateQueries({ queryKey: ['travailleur', travailleur.id] }),
      qc.invalidateQueries({ queryKey: ['travailleurs'] }),
    ]),
    idChamp: travailleurFieldId,
    messageErreur: "Impossible d'enregistrer les modifications",
    messageRechargement: "Les données du travailleur n'ont pas pu être rechargées (ou sont en cours de rechargement). Réessayez dans un instant.",
  });

  const formatDate = (date: string | null | undefined) => formatDateFr(date, '');
  const sexeLabel = travailleur.sexe === 'M' ? 'Masculin' : travailleur.sexe === 'F' ? 'Féminin' : travailleur.sexe === 'Autre' ? 'Autre' : travailleur.sexe || null;

  const champs = (section: SectionTravailleur) => fiche.valeurs && (
    <div className="espace-y-4">
      <TravailleurFormFields
        values={fiche.valeurs}
        errors={fiche.erreurs}
        setField={fiche.setChamp}
        touch={fiche.toucher}
        fields={[...SECTIONS_TRAVAILLEUR[section].champs]}
      />
    </div>
  );

  const corrections = (section: SectionTravailleur) => {
    if (!fiche.edition(section) || !fiche.valeurs) return null;
    const liste = fiche.corrections(section);
    if (liste.length === 0) return null;
    return (
      <BlocCorrections id={`travailleur-${section}`}>
        {liste.map(f => (
          <TravailleurFormFields
            key={f}
            values={fiche.valeurs!}
            errors={fiche.erreurs}
            setField={fiche.setChamp}
            touch={fiche.toucher}
            fields={[f]}
            labelSuffix={`(section « ${SECTIONS_TRAVAILLEUR[sectionDuChamp(f)].titre} »)`}
          />
        ))}
      </BlocCorrections>
    );
  };

  const section = (id: SectionTravailleur, lecture: ReactNode) => (
    <SectionEditable {...fiche.propsSection(id)}>
      {fiche.edition(id) ? champs(id) : <div className="form-grid espace-y-4">{lecture}</div>}
      {corrections(id)}
    </SectionEditable>
  );

  return (
    <div className="grid grid-cols-2 gap-4">
      {section('identite', <>
        <ReadField label="Nom" value={travailleur.nom?.toUpperCase()} />
        <ReadField label="Prénom" value={travailleur.prenom} />
        <ReadField label="Sexe" value={sexeLabel} />
        <ReadField label="Date de naissance" value={formatDate(travailleur.date_naissance)} />
        <ReadField label="Lieu de naissance" value={travailleur.lieu_naissance} />
        <ReadField label="Pays de naissance" value={travailleur.pays_naissance} />
      </>)}

      {section('activite', <>
        <ReadField label="Fonction" value={fonctionLabel(travailleur.fonction)} />
        <ReadField label="Date de début d'activité" value={formatDate(travailleur.date_debut_activite)} />
        <ReadField label="Catégorie réglementaire" value={travailleur.categorie_reglementaire} />
        <ReadField label="Numéro ADELI / RPPS" value={travailleur.numero_adeli_rpps} mono />
      </>)}

      {section('coordonnees', <>
        <ReadField label="Email" value={travailleur.email} />
        <ReadField label="Téléphone" value={travailleur.telephone} mono />
      </>)}

      {section('suivi', <>
        <ReadField label="Numéro sécurité sociale" value={travailleur.numero_securite_sociale ? formatNss(travailleur.numero_securite_sociale) : null} mono />
        <ReadField label="Numéro porteur dosimétrie passive" value={travailleur.numero_porteur_dosimetrie_passive} mono />
        <ReadField label="Numéro dosimétrie opérationnelle" value={travailleur.numero_dosimetrie_operationnelle} mono />
        <ReadField label="Numéro suivi médical" value={travailleur.numero_suivi_medical} mono />
      </>)}
    </div>
  );
}
