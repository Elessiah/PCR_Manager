// Édition en place, section par section, d'une fiche enregistrée par UNE commande qui remplace
// toute la fiche (lot O2 : fiches travailleur et appareil, même principe que l'établissement au
// lot O). Pour chaque section :
// - la charge utile = valeurs enregistrées (dernier chargement réussi) + champs de la section
//   ouverte : la saisie abandonnée d'une autre section ne part jamais ;
// - les valeurs ENREGISTRÉES invalides d'autres sections (donnée ancienne, restaurée, importée,
//   ou devenue incohérente avec la saisie de la section, ex. début d'activité avant les 14 ans)
//   sont proposées à la correction dans la section ouverte et partent avec elle : la fiche
//   n'est jamais bloquée ;
// - aucune charge utile ne part de données périmées (rechargement échoué après un
//   enregistrement, ou cache invalidé par un import) ;
// - le rechargement est attendu avant de refermer la section.
// Compatible Safari 13 : indexOf / filter / compareDocumentPosition seulement.
import { useEffect, useRef, useState } from 'react';
import { useMutation, useQueryClient, type QueryKey } from '@tanstack/react-query';
import { toast } from 'sonner';
import { getErrorMessage } from '../../lib/errors';
import { centrerDansLaVue } from '../../lib/defilement';
import { useEditionSections } from './EditionSection';

export interface DefinitionSection<F extends string> {
  titre: string;
  champs: readonly F[];
  /** id DOM du premier champ (focus à l'ouverture). */
  premierChamp: string;
}

export const MSG_ENREGISTRE_NON_RECHARGE =
  "Modifications enregistrées, mais la fiche n'a pas pu être rechargée : les valeurs affichées peuvent être anciennes. Rouvrez la fiche dans un instant.";

export const MSG_CHAMPS_A_CORRIGER = 'Certains champs sont à corriger : voir les messages en rouge sous les champs.';

export interface OptionsEditionFiche<T, V, F extends keyof V & string, S extends string> {
  /** Fiche enregistrée (dernier chargement), undefined tant qu'elle n'est pas chargée. */
  donnees: T | undefined;
  /** `dataUpdatedAt` de la requête de la fiche. */
  dataUpdatedAt: number;
  /** Clé de la requête de la fiche (contrôle « invalidée sans rechargement réussi »). */
  cle: QueryKey;
  versValeurs: (t: T) => V;
  sections: Readonly<Record<S, DefinitionSection<F>>>;
  /** Tous les champs, dans l'ordre de la fiche. */
  ordre: readonly F[];
  /** Erreurs de toute la fiche (champs vides optionnels jamais en erreur). */
  valider: (v: V) => Partial<Record<F, string>>;
  /** Valeurs telles qu'envoyées (comparaison « modifié »). */
  normaliser: (v: V) => Record<F, unknown>;
  /** Envoi de toute la fiche (même commande que l'ancienne fenêtre « Modifier »). */
  enregistrer: (v: V) => Promise<unknown>;
  /** Invalidations à attendre avant de refermer la section. */
  apresEnregistrement: () => Promise<unknown>;
  idChamp: (f: F) => string;
  messageErreur: string;
  messageRechargement: string;
  messageSucces?: string;
}

const egal = (a: unknown, b: unknown) => (a ?? null) === (b ?? null);

/** Focus sur le premier champ (parmi `ids`) dans l'ordre de la page. */
export function focusPremierChamp(ids: string[]) {
  let premier: HTMLElement | null = null;
  for (const id of ids) {
    const el = document.getElementById(id);
    if (!el) continue;
    if (!premier || (premier.compareDocumentPosition(el) & 2) !== 0) premier = el; // 2 = el précède premier
  }
  premier?.focus();
  centrerDansLaVue(premier);
}

export function useEditionFiche<T, V, F extends keyof V & string, S extends string>(o: OptionsEditionFiche<T, V, F, S>) {
  const queryClient = useQueryClient();
  const { active, terminer } = useEditionSections();
  const sectionActive: S | null = active !== null && Object.prototype.hasOwnProperty.call(o.sections, active) ? active as S : null;
  const opts = useRef(o);
  opts.current = o;

  const [valeurs, setValeurs] = useState<V | null>(null);
  const [touches, setTouches] = useState<Partial<Record<F, boolean>>>({});
  // Champs saisis par l'utilisateur depuis l'ouverture (bloc de corrections compris).
  const [saisis, setSaisis] = useState<Partial<Record<F, boolean>>>({});
  const [tente, setTente] = useState(false);
  const [erreur, setErreur] = useState<string | null>(null);

  // La saisie repart des valeurs enregistrées à chaque ouverture (ou fermeture) d'une section,
  // et suit les données rechargées hors édition ; pendant l'édition, un rechargement ne l'efface pas.
  const precedente = useRef<S | null>(null);
  const { donnees } = o;
  useEffect(() => {
    if (!donnees) return;
    if (sectionActive === null || sectionActive !== precedente.current) {
      setValeurs(opts.current.versValeurs(donnees));
      setTouches({});
      setSaisis({});
      setTente(false);
      setErreur(null);
    }
    precedente.current = sectionActive;
  }, [donnees, sectionActive]);

  // Heure du dernier enregistrement réussi : une charge utile ne part jamais de données
  // chargées avant lui (rechargement échoué), sinon elle effacerait la section enregistrée.
  const enregistreA = useRef(0);
  // Envoi en cours, connu dès l'appel : deux validations rapprochées (double clic, Entrée
  // répétée) avant le rendu suivant n'envoient la fiche qu'une fois.
  const envoi = useRef(false);

  const mutation = useMutation({
    mutationFn: async ({ v }: { section: S; v: V }) => {
      await opts.current.enregistrer(v);
      enregistreA.current = Date.now();
    },
    onSuccess: async (_r, { section }) => {
      // Attendre le rechargement : sinon la section suivante repartirait des anciennes valeurs.
      await opts.current.apresEnregistrement();
      setErreur(null);
      terminer(section);
      // Enregistré, mais la fiche n'a pas été rechargée (rechargement échoué) : la lecture
      // montre encore les anciennes valeurs ; le dire plutôt que de laisser croire à une perte.
      const etat = queryClient.getQueryState(opts.current.cle);
      if (!etat || etat.dataUpdatedAt < enregistreA.current) {
        toast.error(MSG_ENREGISTRE_NON_RECHARGE);
        return;
      }
      if (opts.current.messageSucces) toast.success(opts.current.messageSucces);
    },
    onError: err => {
      const msg = getErrorMessage(err, opts.current.messageErreur);
      setErreur(msg);
      toast.error(msg);
    },
    onSettled: () => {
      envoi.current = false;
    },
  });

  const enregistrees = donnees ? o.versValeurs(donnees) : null;
  const saisie = valeurs ?? enregistrees;

  /** Valeurs envoyées si l'on enregistrait maintenant `champs` : enregistrées + ces champs saisis. */
  const fusion = (champs: readonly F[]): V | null => {
    if (!enregistrees || !saisie) return null;
    const v = { ...enregistrees };
    for (const f of champs) v[f] = saisie[f];
    return v;
  };

  /**
   * Champs d'autres sections à corriger dans la section ouverte : invalides avec leur valeur
   * enregistrée, compte tenu de la saisie de la section (liste stable pendant leur correction).
   * Un champ déjà corrigé par l'utilisateur y reste même si la saisie de la section rend de
   * nouveau valide sa valeur enregistrée : sa correction n'est jamais écartée sans être vue.
   */
  const corrections = (section: S): F[] => {
    const { champs } = o.sections[section];
    const base = fusion(champs);
    if (!base || !saisie || !enregistrees) return [];
    const errs = o.valider(base);
    const a = o.normaliser(saisie);
    const b = o.normaliser(enregistrees);
    return o.ordre.filter(f => champs.indexOf(f) < 0 && (!!errs[f] || (!!saisis[f] && !egal(a[f], b[f]))));
  };

  const champsEnvoyes = (section: S): F[] => [...o.sections[section].champs, ...corrections(section)];

  // Erreurs affichées : champs de la section ouverte (et ses corrections), après la sortie du
  // champ ou une tentative d'enregistrement ; recalculées à chaque frappe.
  const erreurs: Partial<Record<F, string>> = {};
  if (sectionActive) {
    const champs = champsEnvoyes(sectionActive);
    const v = fusion(champs);
    const errs: Partial<Record<F, string>> = v ? o.valider(v) : {};
    for (const f of champs) if (errs[f] && (tente || touches[f])) erreurs[f] = errs[f];
  }
  const aDesErreurs = Object.keys(erreurs).length > 0;
  // Le message « champs à corriger » disparaît dès que plus aucune erreur n'est affichée.
  const erreurAffichee = erreur ?? (tente && aDesErreurs ? MSG_CHAMPS_A_CORRIGER : null);

  const setChamp = (f: F, valeur: V[F]) => {
    setSaisis(s => (s[f] ? s : { ...s, [f]: true }));
    setValeurs(prev => {
      const base = prev ?? enregistrees;
      return base ? { ...base, [f]: valeur } : prev;
    });
  };
  const toucher = (f: F) => setTouches(t => (t[f] ? t : { ...t, [f]: true }));

  const modifie = (section: S): boolean => {
    if (sectionActive !== section || !enregistrees || !saisie) return false;
    const a = o.normaliser(saisie);
    const b = o.normaliser(enregistrees);
    return champsEnvoyes(section).some(f => !egal(a[f], b[f]));
  };

  const enregistrer = (section: S) => {
    if (!donnees || mutation.isPending || envoi.current) return;
    // Données d'avant le dernier enregistrement, ou invalidées (import, restauration…) sans
    // rechargement réussi : rechargées d'abord, jamais de valeur périmée envoyée.
    if (o.dataUpdatedAt < enregistreA.current || queryClient.getQueryState(o.cle)?.isInvalidated) {
      setErreur(o.messageRechargement);
      void queryClient.invalidateQueries({ queryKey: o.cle });
      return;
    }
    setErreur(null);
    setTente(true);
    const champs = champsEnvoyes(section);
    const v = fusion(champs);
    if (!v) return;
    const errs = o.valider(v);
    const enErreur = champs.filter(f => !!errs[f]);
    if (enErreur.length > 0) {
      focusPremierChamp(enErreur.map(o.idChamp));
      return;
    }
    envoi.current = true;
    mutation.mutate({ section, v });
  };

  const propsSection = (section: S) => ({
    id: section,
    titre: o.sections[section].titre,
    premierChamp: o.sections[section].premierChamp,
    modifie: modifie(section),
    enCours: mutation.isPending,
    erreur: sectionActive === section ? erreurAffichee : null,
    onAnnuler: () => setErreur(null),
    onEnregistrer: () => enregistrer(section),
  });

  return {
    sectionActive,
    edition: (section: S) => sectionActive === section,
    /** Saisie en cours (valeurs enregistrées hors édition). */
    valeurs: saisie,
    enregistrees,
    erreurs,
    setChamp,
    toucher,
    corrections,
    propsSection,
  };
}
