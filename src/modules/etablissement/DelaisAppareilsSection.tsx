// Délais de rappel « À prévoir » des appareils (lot H), réglables par établissement :
// contrôle qualité (défaut 2 mois), vérification technique interne (1 mois) et externe
// (3 mois). Stockés dans habilitation_config (exportés / importés comme les délais H11).
import { useEffect, useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { api } from '../../lib/api';
import { useEtablissementId } from '../../context/EtablissementActifContext';
import { FormField, Input } from '../../components/ui/FormField';
import { SectionEditable, useEditionSections } from '../../components/ui/EditionSection';
import { getErrorMessage } from '../../lib/errors';
import { useAlertDelayConfig } from '../../lib/alertDelays';
import { APPAREIL_DELAI_ITEMS, appareilAlertDelay, type AppareilDelaiItem } from '../../lib/appareilEcheances';

/** Libellé et périodicité (mois) : le rappel ne peut pas dépasser la périodicité. */
export const DELAIS_APPAREILS: Readonly<Record<AppareilDelaiItem, { label: string; periode: number; exemple: string }>> = {
  controle_qualite: { label: 'Contrôle qualité', periode: 3, exemple: 'Ex. 2 (mois).' },
  vt_interne: { label: 'Vérification technique interne', periode: 12, exemple: 'Ex. 1 (mois).' },
  vt_externe: { label: 'Vérification technique externe', periode: 36, exemple: 'Ex. 3 (mois).' },
};

/** Délai saisi : nombre entier de mois, de 1 à la périodicité de l'item. */
export function validateDelaiAppareil(item: AppareilDelaiItem, raw: string): string | null {
  const { label, periode, exemple } = DELAIS_APPAREILS[item];
  const s = raw.trim();
  if (!s) return `Le rappel « ${label} » est obligatoire. ${exemple}`;
  if (!/^\d+$/.test(s)) return `Le rappel « ${label} » doit être un nombre entier de mois, sans virgule ni lettre. ${exemple}`;
  const n = Number(s);
  if (n < 1 || n > periode) return `Le rappel « ${label} » doit être compris entre 1 et ${periode} mois (périodicité du contrôle). ${exemple}`;
  return null;
}

type Valeurs = Record<AppareilDelaiItem, string>;

export const SECTION_DELAIS = 'delais-appareils';
const TITRE = 'Rappels des appareils';

export default function DelaisAppareilsSection() {
  const etablissementId = useEtablissementId();
  const qc = useQueryClient();
  const config = useAlertDelayConfig();
  const { active, terminer } = useEditionSections();
  const enEdition = active === SECTION_DELAIS;
  const actuels = Object.fromEntries(APPAREIL_DELAI_ITEMS.map(i => [i, String(appareilAlertDelay(i, config))])) as Valeurs;
  const [edition, setEdition] = useState<Valeurs | null>(null);
  // Délais affichés à l'ouverture (ou au dernier rechargement avant toute frappe) : seuls les
  // délais que l'utilisateur a changés par rapport à eux sont enregistrés. Un délai non touché
  // n'écrase jamais la valeur enregistrée, même chargée ou rechargée après la frappe.
  const [base, setBase] = useState<Valeurs | null>(null);
  const [attempted, setAttempted] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);
  // L'utilisateur a modifié un délai depuis l'ouverture.
  const [touche, setTouche] = useState(false);
  const cleActuels = APPAREIL_DELAI_ITEMS.map(i => actuels[i]).join('|');

  // Ouverture : la saisie part des délais enregistrés ; fermeture (annulation, autre section) : remise à zéro.
  useEffect(() => {
    setEdition(enEdition ? actuels : null);
    setBase(enEdition ? actuels : null);
    setAttempted(false);
    setSubmitError(null);
    setTouche(false);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [enEdition]);

  // Délais enregistrés chargés (ou rechargés) après l'ouverture : la saisie les suit tant que
  // l'utilisateur n'a rien tapé (sinon un enregistrement remettrait les délais par défaut).
  useEffect(() => {
    if (enEdition && !touche) {
      setEdition(actuels);
      setBase(actuels);
    }
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [cleActuels]);

  const valeurs = (enEdition ? edition : null) ?? actuels;
  const erreurs = Object.fromEntries(APPAREIL_DELAI_ITEMS.map(i => [i, validateDelaiAppareil(i, valeurs[i])])) as Record<AppareilDelaiItem, string | null>;
  const reference = base ?? actuels;
  const modifie = enEdition && APPAREIL_DELAI_ITEMS.some(i => valeurs[i].trim() !== reference[i]);

  const mutation = useMutation({
    mutationFn: async ({ v, ref }: { v: Valeurs; ref: Valeurs }) => {
      for (const item of APPAREIL_DELAI_ITEMS) {
        const n = Number(v[item].trim());
        if (n !== Number(ref[item]) && n !== appareilAlertDelay(item, config)) {
          await api.habilitation.propagateAlerte({ etablissementId, itemType: item, delaiMois: n, scope: 'default' });
        }
      }
    },
    onSuccess: async () => {
      await qc.invalidateQueries({ queryKey: ['habilitationConfig'] });
      terminer(SECTION_DELAIS);
      toast.success('Délais de rappel enregistrés');
    },
    onError: (err) => {
      qc.invalidateQueries({ queryKey: ['habilitationConfig'] });
      setSubmitError(getErrorMessage(err, "Impossible d'enregistrer les délais de rappel"));
    },
  });

  const handleSubmit = () => {
    if (!enEdition || !edition) return;
    setAttempted(true);
    const premiere = APPAREIL_DELAI_ITEMS.find(i => erreurs[i]);
    if (premiere) {
      document.getElementById(`delai-appareil-${premiere}`)?.focus();
      return;
    }
    setSubmitError(null);
    mutation.mutate({ v: edition, ref: reference });
  };

  return (
    <SectionEditable
      id={SECTION_DELAIS}
      titre={TITRE}
      className="xl:col-span-2"
      modifie={modifie}
      premierChamp="delai-appareil-controle_qualite"
      enCours={mutation.isPending}
      erreur={submitError}
      onEnregistrer={handleSubmit}
    >
      <p className="text-[13px] text-textSoft">
        Nombre de mois avant l'échéance à partir duquel le contrôle passe « À prévoir » (tableau de bord, Actions, fiche appareil).
      </p>
      <div className="grid grid-cols-3 gap-3">
        {APPAREIL_DELAI_ITEMS.map(item => (
          <FormField
            key={item}
            label={`${DELAIS_APPAREILS[item].label} (mois)`}
            required
            hint={`De 1 à ${DELAIS_APPAREILS[item].periode} mois.`}
            error={enEdition && attempted ? erreurs[item] ?? undefined : undefined}
          >
            <Input
              id={`delai-appareil-${item}`}
              inputMode="numeric"
              maxLength={2}
              value={valeurs[item]}
              disabled={!enEdition}
              onChange={e => {
                setTouche(true);
                setEdition({ ...valeurs, [item]: e.target.value.replace(/\D/g, '') });
              }}
            />
          </FormField>
        ))}
      </div>
    </SectionEditable>
  );
}
