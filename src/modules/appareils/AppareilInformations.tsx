// Onglet « Informations » de la fiche appareil, lot O2 : les cartes « Informations générales »
// et « Caractéristiques techniques » se modifient en place (« Modifier » dans leur en-tête), une
// à la fois, comme la fiche établissement (lot O). Même commande (`appareil_update`, toute la
// fiche), mêmes contrôles que l'ancienne fenêtre « Modifier l'appareil » ; l'autre carte garde
// ses valeurs enregistrées.
import type { ReactNode } from 'react';
import { useQuery, useQueryClient, type QueryKey } from '@tanstack/react-query';
import type { Appareil } from '../../types/domain';
import { api } from '../../lib/api';
import { formatDateFr } from '../../lib/dates';
import { ReadField } from '../../components/ui/ReadField';
import { SectionEditable } from '../../components/ui/EditionSection';
import { BlocCorrections } from '../../components/ui/BlocCorrections';
import { useEditionFiche, type DefinitionSection } from '../../components/ui/useEditionFiche';
import {
  APPAREIL_CHAMPS,
  ChampsAppareil,
  appareilChampId,
  appareilPayload,
  validateAppareil,
  valuesFromAppareil,
  type AppareilChamp,
  type AppareilFormValues,
} from './AppareilModals';
import { appareilTypeLabel } from './labels';
import { useEtablissementId } from '../../context/EtablissementActifContext';

export type SectionAppareil = 'generales' | 'caracteristiques';

export const SECTIONS_APPAREIL: Readonly<Record<SectionAppareil, DefinitionSection<AppareilChamp>>> = {
  generales: {
    titre: 'Informations générales',
    champs: ['designation', 'marque', 'modele', 'numeroSerie', 'type', 'dateMiseEnService', 'lieuUtilisation', 'utilisationPartagee'],
    premierChamp: appareilChampId('designation'),
  },
  caracteristiques: {
    titre: 'Caractéristiques techniques',
    champs: ['tensionNominaleKv', 'intensiteMaximaleMa'],
    premierChamp: appareilChampId('tensionNominaleKv'),
  },
};

const sectionDuChamp = (f: AppareilChamp): SectionAppareil =>
  SECTIONS_APPAREIL.generales.champs.indexOf(f) >= 0 ? 'generales' : 'caracteristiques';

/**
 * Charge utile d'`appareil_update` : un type enregistré hors de la liste (ancienne valeur, ex.
 * « Fixe ») apparaît vide dans le formulaire ; tant qu'aucun type n'est choisi, il est renvoyé
 * tel quel au lieu d'être effacé (une section qui ne montre même pas le type ne doit pas le
 * perdre ; aucune perte de donnée après 1.5.0).
 */
export function payloadConservantType(appareil: Appareil, v: AppareilFormValues) {
  const p = appareilPayload(v);
  if (!v.type && appareil.type_ && !valuesFromAppareil(appareil).type) p.type = appareil.type_;
  return p;
}

export default function AppareilInformations({ appareil, dataUpdatedAt, cle }: {
  appareil: Appareil;
  /** `dataUpdatedAt` et clé de la requête de la fiche (jamais d'envoi depuis un cache périmé). */
  dataUpdatedAt: number;
  cle: QueryKey;
}) {
  const etablissementId = useEtablissementId();
  const qc = useQueryClient();
  // Autres appareils : numéro de série unique (même contrôle que l'ancienne fenêtre).
  const { data: tous } = useQuery({ queryKey: ['appareils', etablissementId], queryFn: () => api.appareil.list(etablissementId) });
  const autres = (Array.isArray(tous) ? tous : []).filter(a => a.id !== appareil.id);

  const fiche = useEditionFiche<Appareil, AppareilFormValues, AppareilChamp, SectionAppareil>({
    donnees: appareil,
    dataUpdatedAt,
    cle,
    versValeurs: valuesFromAppareil,
    sections: SECTIONS_APPAREIL,
    ordre: APPAREIL_CHAMPS,
    valider: v => validateAppareil(v, autres),
    normaliser: appareilPayload,
    // Même appel que l'ancienne fenêtre « Modifier l'appareil » (fiche complète).
    enregistrer: v => api.appareil.update({ id: appareil.id, etablissementId: appareil.etablissement_id, ...payloadConservantType(appareil, v) }),
    apresEnregistrement: () => Promise.all([
      qc.invalidateQueries({ queryKey: ['appareils'] }),
      qc.invalidateQueries({ queryKey: cle }),
    ]),
    idChamp: appareilChampId,
    messageErreur: "Impossible d'enregistrer les modifications",
    messageRechargement: "Les données de l'appareil n'ont pas pu être rechargées (ou sont en cours de rechargement). Réessayez dans un instant.",
  });

  const erreur = (k: AppareilChamp) => fiche.erreurs[k];

  const section = (id: SectionAppareil, lecture: ReactNode) => {
    const liste = fiche.edition(id) && fiche.valeurs ? fiche.corrections(id) : [];
    return (
      <SectionEditable {...fiche.propsSection(id)}>
        {fiche.edition(id) && fiche.valeurs ? (
          <ChampsAppareil values={fiche.valeurs} set={fiche.setChamp} blur={fiche.toucher} erreur={erreur} champs={SECTIONS_APPAREIL[id].champs} />
        ) : (
          <div className="grid grid-cols-2 gap-y-3.5 gap-x-5">{lecture}</div>
        )}
        {liste.length > 0 && fiche.valeurs && (
          <BlocCorrections id={`appareil-${id}`}>
            {liste.map(f => (
              <ChampsAppareil
                key={f}
                values={fiche.valeurs!}
                set={fiche.setChamp}
                blur={fiche.toucher}
                erreur={erreur}
                champs={[f]}
                suffixe={`(section « ${SECTIONS_APPAREIL[sectionDuChamp(f)].titre} »)`}
                uneColonne
              />
            ))}
          </BlocCorrections>
        )}
      </SectionEditable>
    );
  };

  return (
    <div className="grid grid-cols-2 gap-3.5">
      {section('generales', <>
        <div className="col-span-2">
          <ReadField label="Désignation" value={appareil.designation} />
        </div>
        <ReadField label="Marque" value={appareil.marque} />
        <ReadField label="Modèle" value={appareil.modele} />
        <div className="col-span-2">
          <ReadField label="Numéro de série" value={appareil.numero_serie} mono />
        </div>
        <ReadField label="Type" value={appareilTypeLabel(appareil.type_)} />
        <ReadField
          label="Mise en service"
          value={appareil.date_mise_en_service ? formatDateFr(appareil.date_mise_en_service) : appareil.annee_mise_en_service?.toString()}
        />
        <div className="col-span-2">
          <ReadField label="Lieu d'utilisation" value={appareil.lieu_utilisation} />
        </div>
        <ReadField label="Utilisation partagée" value={appareil.utilisation_partagee ? 'Oui' : 'Non'} />
      </>)}

      {section('caracteristiques', <>
        <ReadField mono label="Tension nominale (kV)" value={appareil.tension_nominale_kv ? `${appareil.tension_nominale_kv} kV` : null} />
        <ReadField mono label="Intensité maximale (mA)" value={appareil.intensite_maximale_ma ? `${appareil.intensite_maximale_ma} mA` : null} />
      </>)}
    </div>
  );
}
