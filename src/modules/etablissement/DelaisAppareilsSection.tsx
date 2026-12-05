// Délais de rappel « À prévoir » des appareils (lot H), réglables par établissement :
// contrôle qualité (défaut 2 mois), vérification technique interne (1 mois) et externe
// (3 mois). Stockés dans habilitation_config (exportés / importés comme les délais H11).
import React, { useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { api } from '../../lib/api';
import { Button } from '../../components/ui/Button';
import { Card, CardBody, CardHead, CardTitle } from '../../components/ui/Card';
import { FormError, FormField, Input } from '../../components/ui/FormField';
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

export default function DelaisAppareilsSection() {
  const qc = useQueryClient();
  const config = useAlertDelayConfig();
  const actuels = Object.fromEntries(APPAREIL_DELAI_ITEMS.map(i => [i, String(appareilAlertDelay(i, config))])) as Valeurs;
  const [edition, setEdition] = useState<Valeurs | null>(null);
  const [attempted, setAttempted] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);

  const valeurs = edition ?? actuels;
  const erreurs = Object.fromEntries(APPAREIL_DELAI_ITEMS.map(i => [i, validateDelaiAppareil(i, valeurs[i])])) as Record<AppareilDelaiItem, string | null>;

  const mutation = useMutation({
    mutationFn: async (v: Valeurs) => {
      for (const item of APPAREIL_DELAI_ITEMS) {
        const n = Number(v[item].trim());
        if (n !== appareilAlertDelay(item, config)) {
          await api.habilitation.propagateAlerte({ itemType: item, delaiMois: n, scope: 'default' });
        }
      }
    },
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['habilitationConfig'] });
      setEdition(null);
      setAttempted(false);
      toast.success('Délais de rappel enregistrés');
      setTimeout(() => document.getElementById('delai-appareil-modifier')?.focus(), 0);
    },
    onError: (err) => {
      qc.invalidateQueries({ queryKey: ['habilitationConfig'] });
      setSubmitError(getErrorMessage(err, "Impossible d'enregistrer les délais de rappel"));
    },
  });

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (!edition) return;
    setAttempted(true);
    const premiere = APPAREIL_DELAI_ITEMS.find(i => erreurs[i]);
    if (premiere) {
      document.getElementById(`delai-appareil-${premiere}`)?.focus();
      return;
    }
    setSubmitError(null);
    mutation.mutate(edition);
  };

  return (
    <Card className="xl:col-span-2" role="region" aria-label="Rappels des appareils">
      <CardHead>
        <CardTitle>Rappels des appareils</CardTitle>
      </CardHead>
      <CardBody>
        <form onSubmit={handleSubmit} noValidate className="space-y-3">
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
                error={attempted ? erreurs[item] ?? undefined : undefined}
              >
                <Input
                  id={`delai-appareil-${item}`}
                  inputMode="numeric"
                  maxLength={2}
                  value={valeurs[item]}
                  disabled={!edition}
                  onChange={e => setEdition({ ...valeurs, [item]: e.target.value.replace(/\D/g, '') })}
                />
              </FormField>
            ))}
          </div>
          <FormError>{submitError}</FormError>
          <div className="flex gap-2 justify-end">
            {edition ? (
              <>
                <Button type="button" variant="ghost" onClick={() => { setEdition(null); setAttempted(false); setSubmitError(null); setTimeout(() => document.getElementById('delai-appareil-modifier')?.focus(), 0); }}>Annuler</Button>
                <Button type="submit" variant="primary" disabled={mutation.isPending}>{mutation.isPending ? 'Enregistrement…' : 'Enregistrer'}</Button>
              </>
            ) : (
              <Button
                id="delai-appareil-modifier"
                type="button"
                onClick={() => {
                  setEdition(actuels);
                  setTimeout(() => document.getElementById('delai-appareil-controle_qualite')?.focus(), 0);
                }}
              >
                Modifier les rappels
              </Button>
            )}
          </div>
        </form>
      </CardBody>
    </Card>
  );
}
