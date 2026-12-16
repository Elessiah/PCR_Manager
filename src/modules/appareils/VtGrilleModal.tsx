// Grille de vérification technique interne (lot H) : tout est obligatoire, pas de brouillon.
// Date du jour par défaut, salle = lieu d'utilisation de l'appareil (modifiable ici seulement),
// détecteur et réglages repris de la dernière VT interne de l'appareil, intervenant suggéré ;
// doses (µSv/h) et cotations vides.
import { useState } from 'react';
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { api } from '../../lib/api';
import { todayIso, validateDate } from '../../lib/dates';
import { getErrorMessage } from '../../lib/errors';
import { COTATIONS_VT, VT_DOSES, VT_ITEMS, derniereGrille, suggestionsUniques } from '../../lib/vtInterne';
import { DateInput } from '../../components/ui/DateInput';
import { FormError, FormField, Input, Textarea } from '../../components/ui/FormField';
import type { Appareil, CotationVt, GrilleVtSaisie, VtInterneGrille } from '../../types/domain';
import { FormActions, ModalShell, focusFirstError } from './AppareilModals';
import { parseDecimalFr } from './labels';
import { useEtablissementId } from '../../context/EtablissementActifContext';

export interface GrilleValeurs {
  date_realisation: string;
  intervenant: string;
  salle: string;
  detecteur_marque: string;
  detecteur_type: string;
  detecteur_numero: string;
  detecteur_date_etalonnage: string;
  reglage_distance: string;
  reglage_kv: string;
  reglage_ma: string;
  reglage_mode: string;
  dose_1m: string;
  dose_paravent: string;
  dose_poste_commande: string;
  dose_salle_reveil: string;
  cotations: Record<string, CotationVt | undefined>;
}

const nombre = (n: number | undefined) => (n === undefined || !Number.isFinite(n) ? '' : String(n).replace('.', ','));

/** Valeurs initiales : grille modifiée, sinon reprise de la précédente (détecteur, réglages). */
export function valeursInitiales(
  appareil: Pick<Appareil, 'lieu_utilisation'>,
  grille: VtInterneGrille | undefined,
  precedente: VtInterneGrille | undefined,
): GrilleValeurs {
  const src = grille ?? precedente;
  return {
    date_realisation: grille?.date_realisation.slice(0, 10) ?? todayIso(),
    intervenant: grille?.intervenant ?? '',
    salle: grille?.salle ?? appareil.lieu_utilisation ?? '',
    detecteur_marque: src?.detecteur_marque ?? '',
    detecteur_type: src?.detecteur_type ?? '',
    detecteur_numero: src?.detecteur_numero ?? '',
    detecteur_date_etalonnage: src?.detecteur_date_etalonnage ?? '',
    reglage_distance: src?.reglage_distance ?? '',
    reglage_kv: nombre(src?.reglage_kv),
    reglage_ma: nombre(src?.reglage_ma),
    reglage_mode: src?.reglage_mode ?? '',
    dose_1m: nombre(grille?.dose_1m),
    dose_paravent: nombre(grille?.dose_paravent),
    dose_poste_commande: nombre(grille?.dose_poste_commande),
    dose_salle_reveil: nombre(grille?.dose_salle_reveil),
    cotations: Object.fromEntries((grille?.items ?? []).map(i => [i.code, i.cotation])),
  };
}

const CHAMPS_REPRIS = [
  'detecteur_marque', 'detecteur_type', 'detecteur_numero', 'detecteur_date_etalonnage',
  'reglage_distance', 'reglage_kv', 'reglage_ma', 'reglage_mode',
] as const;

/**
 * Reprise tardive de la précédente grille (requête arrivée après l'ouverture) : ne complète que
 * les champs détecteur / réglages encore vides, sans toucher à ce qui est déjà saisi (doses, cotations…).
 */
export function completerDepuisPrecedente(
  v: GrilleValeurs,
  appareil: Pick<Appareil, 'lieu_utilisation'>,
  precedente: VtInterneGrille,
): GrilleValeurs {
  const repris = valeursInitiales(appareil, undefined, precedente);
  const out = { ...v };
  for (const k of CHAMPS_REPRIS) if (!v[k].trim()) out[k] = repris[k];
  return out;
}

const TEXTES: Array<[keyof GrilleValeurs, string]> = [
  ['intervenant', "L'intervenant"],
  ['salle', 'La salle'],
  ['detecteur_marque', 'La marque du détecteur'],
  ['detecteur_type', 'Le type du détecteur'],
  ['detecteur_numero', 'Le numéro du détecteur'],
  ['reglage_distance', 'La distance'],
  ['reglage_mode', 'Le mode'],
];

export type GrilleErreurs = Partial<Record<string, string>>;

/** Ordre des champs (focus sur la première erreur). */
export const ORDRE_CHAMPS = [
  'date_realisation', 'intervenant', 'salle', 'detecteur_marque', 'detecteur_type', 'detecteur_numero',
  'detecteur_date_etalonnage', 'reglage_distance', 'reglage_kv', 'reglage_ma', 'reglage_mode',
  'dose_1m', 'dose_paravent', 'dose_poste_commande', 'dose_salle_reveil', ...VT_ITEMS.map(i => `item_${i.code}`), 'observations',
] as const;

/** Validation : tout est obligatoire ; kV et mA > 0, doses ≥ 0 ; dates jamais futures. */
export function validateGrille(v: GrilleValeurs): GrilleErreurs {
  const e: GrilleErreurs = {};
  const date = validateDate(v.date_realisation, { label: 'La date de la vérification', required: true, notFuture: true, min: '1950-01-01' });
  if (date) e.date_realisation = date;
  for (const [k, label] of TEXTES) {
    const t = String(v[k]).trim();
    if (!t) e[k] = `${label} est obligatoire.`;
    else if (t.length > 200) e[k] = `${label} : 200 caractères au maximum.`;
  }
  const etal = validateDate(v.detecteur_date_etalonnage, { label: "La date d'étalonnage du détecteur", required: true, notFuture: true, min: '1950-01-01' });
  if (etal) e.detecteur_date_etalonnage = etal;
  const positif = (k: 'reglage_kv' | 'reglage_ma', label: string, ex: string) => {
    const n = parseDecimalFr(v[k]);
    if (n === null || Number.isNaN(n) || n <= 0) e[k] = `${label} doit être un nombre positif. Ex. ${ex}.`;
  };
  positif('reglage_kv', 'La tension (kV)', '70');
  positif('reglage_ma', "L'intensité (mA)", '5');
  for (const d of VT_DOSES) {
    const n = parseDecimalFr(v[d.champ]);
    if (n === null || Number.isNaN(n) || n < 0) e[d.champ] = `Saisissez le débit de dose en µSv/h (nombre positif ou nul). Ex. 0,5.`;
  }
  for (const i of VT_ITEMS) {
    if (!v.cotations[i.code]) e[`item_${i.code}`] = 'Cotez cet élément : C, NC ou AR.';
  }
  return e;
}

/** Saisie envoyée au backend (valeurs déjà validées). */
export function versSaisie(v: GrilleValeurs): GrilleVtSaisie {
  const n = (s: string) => parseDecimalFr(s) as number;
  return {
    date_realisation: v.date_realisation,
    intervenant: v.intervenant.trim(),
    salle: v.salle.trim(),
    detecteur_marque: v.detecteur_marque.trim(),
    detecteur_type: v.detecteur_type.trim(),
    detecteur_numero: v.detecteur_numero.trim(),
    detecteur_date_etalonnage: v.detecteur_date_etalonnage,
    reglage_distance: v.reglage_distance.trim(),
    reglage_kv: n(v.reglage_kv),
    reglage_ma: n(v.reglage_ma),
    reglage_mode: v.reglage_mode.trim(),
    dose_1m: n(v.dose_1m),
    dose_paravent: n(v.dose_paravent),
    dose_poste_commande: n(v.dose_poste_commande),
    dose_salle_reveil: n(v.dose_salle_reveil),
    items: VT_ITEMS.map(i => ({ code: i.code, cotation: v.cotations[i.code] as CotationVt })),
  };
}

/** Longueur maximale des observations (comme à la saisie simple). */
export const OBSERVATIONS_MAX = 2000;

export function VtGrilleModal({ appareil, grille, observations: observationsInitiales, onClose }: {
  appareil: Pick<Appareil, 'id' | 'designation' | 'lieu_utilisation'>;
  /** Grille modifiée ; absente : nouvelle vérification. */
  grille?: VtInterneGrille;
  /** Observations de la vérification modifiée (notes d'un import comprises). */
  observations?: string | null;
  onClose: () => void;
}) {
  const etablissementId = useEtablissementId();
  const qc = useQueryClient();
  const { data: grilles = [] } = useQuery({ queryKey: ['vtGrilles', etablissementId], queryFn: () => api.vtInterne.list(etablissementId) });
  const { data: verifications = [] } = useQuery({ queryKey: ['verifications', etablissementId], queryFn: () => api.verification.list(etablissementId) });
  const precedente = derniereGrille(grilles.filter(g => g.verification_id !== grille?.verification_id), appareil.id);
  const [valeurs, setValeurs] = useState<GrilleValeurs>(() => valeursInitiales(appareil, grille, precedente));
  // Détecteur et réglages repris de la précédente une fois chargée (nouvelle grille encore vide).
  const [reprise, setReprise] = useState(Boolean(grille || precedente));
  if (!reprise && precedente) {
    setReprise(true);
    setValeurs(v => completerDepuisPrecedente(v, appareil, precedente));
  }
  const [attempted, setAttempted] = useState(false);
  const [submitError, setSubmitError] = useState<string | null>(null);

  const intervenants = suggestionsUniques([
    ...grilles.map(g => g.intervenant),
    ...verifications.filter(v => v.type_ === 'annuelle_interne').map(v => v.realise_par),
  ]);

  const [initiales] = useState(valeurs);
  const [observations, setObservations] = useState(observationsInitiales ?? '');
  const modifiee = JSON.stringify(valeurs) !== JSON.stringify(initiales) || observations !== (observationsInitiales ?? '');
  const errors: GrilleErreurs = {
    ...validateGrille(valeurs),
    ...([...observations.trim()].length > OBSERVATIONS_MAX ? { observations: `Les observations : ${OBSERVATIONS_MAX} caractères au maximum.` } : {}),
  };
  const shown = (k: string) => (attempted ? errors[k] : undefined);
  const set = (k: keyof Omit<GrilleValeurs, 'cotations'>) => (val: string) => setValeurs(v => ({ ...v, [k]: val }));
  const coter = (code: string, c: CotationVt) => setValeurs(v => ({ ...v, cotations: { ...v.cotations, [code]: c } }));

  const mutation = useMutation({
    mutationFn: async () => {
      const saisie = versSaisie(valeurs);
      const obs = observations.trim() || null;
      if (grille) await api.vtInterne.update(grille.verification_id, saisie, obs);
      else await api.vtInterne.create(appareil.id, saisie, obs);
    },
    // Fenêtre fermée une fois grilles et vérifications relues : « Modifier » rouvert aussitôt
    // ne renvoie jamais d'anciennes observations (elles remplaceraient celles enregistrées).
    onSuccess: async () => {
      await Promise.all([
        qc.invalidateQueries({ queryKey: ['vtGrilles'] }),
        qc.invalidateQueries({ queryKey: ['verifications'] }),
      ]);
      toast.success(grille ? 'Vérification modifiée' : 'Vérification enregistrée');
      onClose();
    },
    onError: (err: unknown) => setSubmitError(getErrorMessage(err, "Impossible d'enregistrer la vérification")),
  });

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    setAttempted(true);
    if (Object.keys(errors).length > 0) {
      focusFirstError(errors, ORDRE_CHAMPS, 'vtg');
      return;
    }
    setSubmitError(null);
    mutation.mutate();
  };

  const texte = (k: keyof Omit<GrilleValeurs, 'cotations'>, label: string, hint?: string, extra?: React.InputHTMLAttributes<HTMLInputElement>) => (
    <FormField label={label} required hint={hint} error={shown(k)}>
      <Input id={`vtg-${k}`} value={valeurs[k]} onChange={e => set(k)(e.target.value)} maxLength={200} {...extra} />
    </FormField>
  );

  return (
    <ModalShell title={grille ? 'Modifier la vérification technique interne' : 'Vérification technique interne — grille'} onClose={onClose} wide dirty={modifiee}>
      <form onSubmit={handleSubmit} className="espace-y-5" noValidate>
        <p className="text-[12.5px] text-textMuted">Appareil contrôlé : <strong>{appareil.designation}</strong>. Tous les champs sont obligatoires, sauf les observations.</p>
        <div className="grid grid-cols-2 gap-3">
          <FormField label="Date" required hint="Ex. 15/03/2025. Ne peut pas être dans le futur." error={shown('date_realisation')}>
            <DateInput id="vtg-date_realisation" value={valeurs.date_realisation} onChange={set('date_realisation')} max={todayIso()} autoFocus />
          </FormField>
          {texte('intervenant', 'Intervenant', 'Ex. Jean Martin (PCR)', { list: 'vtg-intervenants' })}
        </div>
        <datalist id="vtg-intervenants">
          {intervenants.map(s => <option key={s} value={s} />)}
        </datalist>
        {texte('salle', 'Salle', "Lieu d'utilisation de l'appareil, modifiable pour cette vérification.")}

        <fieldset className="espace-y-3">
          <legend className="text-[13px] font-semibold mb-1">Détecteur utilisé</legend>
          <div className="grid grid-cols-2 gap-3">
            {texte('detecteur_marque', 'Marque')}
            {texte('detecteur_type', 'Type')}
            {texte('detecteur_numero', 'Numéro')}
            <FormField label="Date d'étalonnage" required hint="Ex. 10/01/2025." error={shown('detecteur_date_etalonnage')}>
              <DateInput id="vtg-detecteur_date_etalonnage" value={valeurs.detecteur_date_etalonnage} onChange={set('detecteur_date_etalonnage')} max={todayIso()} />
            </FormField>
          </div>
        </fieldset>

        <fieldset className="espace-y-3">
          <legend className="text-[13px] font-semibold mb-1">Réglages appliqués</legend>
          <div className="grid grid-cols-2 gap-3">
            {texte('reglage_distance', 'Distance foyer / diffuseur', 'Ex. 1 m')}
            {texte('reglage_mode', 'Mode', 'Ex. Graphie')}
            {texte('reglage_kv', 'Haute tension (kV)', 'Ex. 70', { inputMode: 'decimal', maxLength: 20 })}
            {texte('reglage_ma', 'Intensité (mA)', 'Ex. 5', { inputMode: 'decimal', maxLength: 20 })}
          </div>
        </fieldset>

        <fieldset className="espace-y-3">
          <legend className="text-[13px] font-semibold mb-1">Résultats (µSv/h)</legend>
          <div className="grid grid-cols-2 gap-3">
            {VT_DOSES.map(d => (
              <FormField key={d.champ} label={d.libelle} required hint="En µSv/h. Ex. 0,5" error={shown(d.champ)}>
                <Input id={`vtg-${d.champ}`} inputMode="decimal" maxLength={20} value={valeurs[d.champ]} onChange={e => set(d.champ)(e.target.value)} />
              </FormField>
            ))}
          </div>
        </fieldset>

        <fieldset>
          <legend className="text-[13px] font-semibold mb-2">Autres contrôles — C : conforme, NC : non concerné, AR : à réaliser</legend>
          <div className="divide-y divide-border border border-border rounded-md">
            {VT_ITEMS.map(item => {
              const err = shown(`item_${item.code}`);
              return (
                <div
                  key={item.code}
                  role="radiogroup"
                  aria-label={item.libelle}
                  aria-invalid={err ? true : undefined}
                  aria-describedby={err ? `vtg-erreur_${item.code}` : undefined}
                  className="flex items-center gap-3 px-3 py-2"
                >
                  <div className="flex-1 text-[13px]">
                    {item.libelle}
                    {err && <div id={`vtg-erreur_${item.code}`} role="alert" className="text-danger text-[12px] mt-0.5">{err}</div>}
                  </div>
                  {COTATIONS_VT.map((c, k) => (
                    <label key={c.value} className="inline-flex items-center gap-1 text-[12.5px] font-semibold cursor-pointer" title={c.label}>
                      <input
                        id={k === 0 ? `vtg-item_${item.code}` : undefined}
                        type="radio"
                        name={`vtg-${item.code}`}
                        value={c.value}
                        checked={valeurs.cotations[item.code] === c.value}
                        onChange={() => coter(item.code, c.value)}
                        aria-label={c.label}
                      />
                      {c.court}
                    </label>
                  ))}
                </div>
              );
            })}
          </div>
        </fieldset>

        <FormField label="Observations" hint="Facultatif. Les notes ajoutées par un import de sauvegarde peuvent être corrigées ou retirées ici." error={shown('observations')}>
          <Textarea
            id="vtg-observations"
            value={observations}
            onChange={e => setObservations(e.target.value)}
            className="resize-none h-20"
            placeholder="Ex. Conforme, aucune non-conformité relevée"
          />
        </FormField>

        <FormError>{submitError}</FormError>
        <FormActions onCancel={onClose} pending={mutation.isPending} submitLabel={grille ? 'Enregistrer' : 'Enregistrer la vérification'} />
      </form>
    </ModalShell>
  );
}
