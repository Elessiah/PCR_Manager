import React, { useCallback, useEffect, useId, useLayoutEffect, useRef, useState } from 'react';
import { Calendar } from 'lucide-react';
import { cn } from '../../lib/cn';
import { isoToFr, isValidIsoDate, maskFrDate, normalizeDateValue, parseFrDate } from '../../lib/dates';
import { Input } from './FormField';
import { Calendrier } from './Calendrier';

export interface DateInputProps
  extends Omit<React.InputHTMLAttributes<HTMLInputElement>, 'value' | 'onChange' | 'type' | 'min' | 'max'> {
  /**
   * Valeur ISO « AAAA-MM-JJ », ou '' si vide.
   * Pendant une saisie incomplète/invalide, c'est le texte brut (ex. « 15/03 »),
   * que `validateDate()` signale comme invalide.
   */
  value: string;
  onChange: (value: string) => void;
  invalid?: boolean;
  /** Bornes ISO du calendrier : jours hors bornes non sélectionnables (la saisie clavier reste libre : validez avec validateDate). */
  min?: string;
  max?: string;
  /** Affiche le bouton calendrier (défaut : true). */
  showPicker?: boolean;
}

/**
 * Saisie de date au format français JJ/MM/AAAA, indépendante de la langue du système.
 * - les « / » s'insèrent automatiquement (taper 15031985 → 15/03/1985) ;
 * - formats souples acceptés : 15-03-1985, 15.03.85, 1/3/1985… normalisés à la sortie du champ ;
 * - bouton calendrier optionnel : calendrier intégré (pas le sélecteur natif, inopérant dans le
 *   WebKit des Mac anciens), en français, semaine commençant le lundi, utilisable au clavier.
 */
export const DateInput = React.forwardRef<HTMLInputElement, DateInputProps>(
  ({ value, onChange, invalid, min, max, showPicker = true, className, onBlur, placeholder, disabled, ...rest }, ref) => {
    const [text, setText] = useState(() => {
      const n = normalizeDateValue(value);
      return n ? isoToFr(n) : value ?? '';
    });
    // Texte courant, lisible avant le rendu suivant : choisir un jour rend le focus au bouton
    // dans le même gestionnaire, et la sortie du champ qui en découle doit lire la date choisie,
    // pas l'ancien texte (sinon la date choisie serait remplacée par la précédente).
    const texteRef = useRef(text);
    const changerTexte = (t: string) => {
      texteRef.current = t;
      setText(t);
    };
    const [ouvert, setOuvert] = useState(false);
    const zoneRef = useRef<HTMLDivElement>(null);
    const boutonRef = useRef<HTMLButtonElement>(null);
    const inputRef = useRef<HTMLInputElement | null>(null);
    const setRefs = useCallback((el: HTMLInputElement | null) => {
      inputRef.current = el;
      if (typeof ref === 'function') ref(el);
      else if (ref) ref.current = el;
    }, [ref]);
    const calendrierId = useId();
    // Dernier texte remonté au parent : une saisie en cours (« 2016/11/2 ») n'est pas une valeur héritée.
    const emitted = useRef<string | null>(null);

    // Synchronise quand la valeur change de l'extérieur (reset du formulaire, préremplissage…),
    // pendant le rendu et non dans un effet : le texte affiché suit la valeur dès le même rendu.
    // Avec un effet, une frappe arrivée entre le rendu et l'effet (ex. juste après l'ouverture
    // d'une fenêtre qui préremplit la date du jour) était remplacée par la valeur préremplie.
    // Le rendu ne lit et n'écrit que l'état (`text`) : la référence suit le texte affiché après
    // chaque commit (effet de mise en page ci-dessous), jamais un rendu abandonné.
    const [valeurVue, setValeurVue] = useState(value);
    if (value !== valeurVue) {
      setValeurVue(value);
      let suivant: string | null = null;
      if (isValidIsoDate(value)) {
        if (parseFrDate(text) !== value) suivant = isoToFr(value);
      } else if (!value) {
        if (text !== '') suivant = '';
      } else if (value !== emitted.current) {
        // Valeur enregistrée dans un ancien format (« 2016/11/02 », « 1976-04-12 00:00:00 ») :
        // affichée en JJ/MM/AAAA (remontée en ISO par l'effet ci-dessous).
        // Une saisie en cours (texte émis par ce champ) n'est jamais concernée.
        const n = normalizeDateValue(value);
        if (n) suivant = isoToFr(n);
      }
      if (suivant !== null) setText(suivant);
    }
    useLayoutEffect(() => {
      texteRef.current = text;
    }, [text]);

    // Valeur dans un ancien format : remontée en ISO, pour que l'enregistrement l'accepte.
    useEffect(() => {
      if (value && !isValidIsoDate(value) && value !== emitted.current) {
        const n = normalizeDateValue(value);
        if (n) onChange(n);
      }
      // eslint-disable-next-line react-hooks/exhaustive-deps
    }, [value]);

    const emit = (t: string) => {
      const iso = parseFrDate(t);
      const send = (v: string) => {
        emitted.current = v;
        onChange(v);
      };
      // Ne pas émettre l'ISO tant que l'année n'est pas complète (évite « 15/03/19 » → 2019).
      // Année en tête : le jour doit être sur 2 chiffres (« 2016/11/2 » : « 25 » peut suivre).
      const complete =
        /\d{4}\s*$/.test(t) ||
        (/^\s*\d{4}[-/.]\d{1,2}[-/.]\d{2}(?!\d)/.test(t) && normalizeDateValue(t) !== null);
      if (!t.trim()) send('');
      else if (iso && complete) send(iso);
      else send(t);
    };

    // Date choisie dans le calendrier alors que le champ avait le focus : déjà remontée au parent,
    // la sortie du champ qui suit ne la renvoie pas une seconde fois (elle appelle seulement onBlur).
    const choixEmis = useRef<string | null>(null);

    const handleChange = (e: React.ChangeEvent<HTMLInputElement>) => {
      choixEmis.current = null;
      const masked = maskFrDate(e.target.value, texteRef.current);
      changerTexte(masked);
      emit(masked);
    };

    const handleBlur = (e: React.FocusEvent<HTMLInputElement>) => {
      const iso = parseFrDate(texteRef.current);
      const dejaEmis = iso !== null && choixEmis.current === iso;
      choixEmis.current = null;
      if (iso) {
        changerTexte(isoToFr(iso));
        if (!dejaEmis) onChange(iso);
      }
      onBlur?.(e);
    };

    // Champ désactivé (ou bouton retiré) pendant l'ouverture : le calendrier se referme.
    useEffect(() => {
      if (disabled || !showPicker) setOuvert(false);
    }, [disabled, showPicker]);

    const fermer = useCallback((rendreFocus: boolean) => {
      setOuvert(false);
      if (rendreFocus) boutonRef.current?.focus();
    }, []);

    const choisir = (iso: string) => {
      changerTexte(isoToFr(iso));
      const input = inputRef.current;
      onChange(iso);
      // Champ encore focalisé (les boutons du calendrier ne prennent pas le focus) : le focus
      // rendu au bouton le fait sortir pour de bon, et sa sortie appelle onBlur.
      if (input && document.activeElement === input && boutonRef.current) {
        choixEmis.current = iso;
        fermer(true);
        return;
      }
      // Choisir une date termine la saisie du champ : les validations « à la sortie du champ »
      // (onBlur des formulaires) s'appliquent comme après une saisie au clavier.
      if (input && onBlur) onBlur({ target: input, currentTarget: input, relatedTarget: null, type: 'blur' } as unknown as React.FocusEvent<HTMLInputElement>);
      fermer(true);
    };

    return (
      <div ref={zoneRef} className={cn('relative', className)}>
        <Input
          ref={setRefs}
          type="text"
          inputMode="numeric"
          autoComplete="off"
          maxLength={10}
          placeholder={placeholder ?? 'JJ/MM/AAAA'}
          value={text}
          onChange={handleChange}
          onBlur={handleBlur}
          invalid={invalid}
          disabled={disabled}
          className={cn('font-mono tabular-nums', showPicker && 'pr-9')}
          {...rest}
        />
        {showPicker && !disabled && (
          <>
            <button
              ref={boutonRef}
              type="button"
              // Calendrier ouvert : la pression ne déplace pas le focus (Safari le donnerait au
              // panneau focalisable parent, ce qui fermerait le calendrier avant le clic, qui le
              // rouvrirait) ; le clic le ferme et rend le focus au bouton.
              onMouseDown={e => { if (ouvert) e.preventDefault(); }}
              onClick={() => { if (ouvert) fermer(true); else setOuvert(true); }}
              className="absolute right-1 top-1/2 -translate-y-1/2 p-1.5 rounded text-textSoft hover:text-text hover:bg-surfaceHover"
              aria-label="Choisir dans le calendrier"
              title="Choisir dans le calendrier"
              aria-haspopup="dialog"
              aria-expanded={ouvert}
              aria-controls={ouvert ? calendrierId : undefined}
            >
              <Calendar className="w-4 h-4" aria-hidden="true" />
            </button>
            {ouvert && (
              <Calendrier
                id={calendrierId}
                valeur={normalizeDateValue(value)}
                min={min}
                max={max}
                ancreRef={zoneRef}
                zoneRef={zoneRef}
                onSelect={choisir}
                onClose={fermer}
              />
            )}
          </>
        )}
      </div>
    );
  }
);

DateInput.displayName = 'DateInput';
