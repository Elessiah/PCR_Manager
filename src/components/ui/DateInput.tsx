import React, { useEffect, useRef, useState } from 'react';
import { Calendar } from 'lucide-react';
import { cn } from '../../lib/cn';
import { isoToFr, isValidIsoDate, maskFrDate, normalizeDateValue, parseFrDate } from '../../lib/dates';
import { Input } from './FormField';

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
  /** Bornes ISO du calendrier (n'empêchent pas la saisie clavier : validez avec validateDate). */
  min?: string;
  max?: string;
  /** Affiche le bouton calendrier (défaut : true). */
  showPicker?: boolean;
}

/**
 * Saisie de date au format français JJ/MM/AAAA, indépendante de la langue du système.
 * - les « / » s'insèrent automatiquement (taper 15031985 → 15/03/1985) ;
 * - formats souples acceptés : 15-03-1985, 15.03.85, 1/3/1985… normalisés à la sortie du champ ;
 * - bouton calendrier optionnel.
 */
export const DateInput = React.forwardRef<HTMLInputElement, DateInputProps>(
  ({ value, onChange, invalid, min, max, showPicker = true, className, onBlur, placeholder, disabled, ...rest }, ref) => {
    const [text, setText] = useState(() => {
      const n = normalizeDateValue(value);
      return n ? isoToFr(n) : value ?? '';
    });
    const pickerRef = useRef<HTMLInputElement>(null);
    // Dernier texte remonté au parent : une saisie en cours (« 2016/11/2 ») n'est pas une valeur héritée.
    const emitted = useRef<string | null>(null);

    // Synchronise quand la valeur change de l'extérieur (reset du formulaire, préremplissage…).
    useEffect(() => {
      if (isValidIsoDate(value)) {
        if (parseFrDate(text) !== value) setText(isoToFr(value));
      } else if (!value) {
        if (text !== '') setText('');
      } else if (value !== emitted.current) {
        // Valeur enregistrée dans un ancien format (« 2016/11/02 », « 1976-04-12 00:00:00 ») :
        // affichée en JJ/MM/AAAA et remontée en ISO, pour que l'enregistrement l'accepte.
        // Une saisie en cours (texte émis par ce champ) n'est jamais concernée.
        const n = normalizeDateValue(value);
        if (n) {
          setText(isoToFr(n));
          onChange(n);
        }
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

    const handleChange = (e: React.ChangeEvent<HTMLInputElement>) => {
      const masked = maskFrDate(e.target.value, text);
      setText(masked);
      emit(masked);
    };

    const handleBlur = (e: React.FocusEvent<HTMLInputElement>) => {
      const iso = parseFrDate(text);
      if (iso) {
        setText(isoToFr(iso));
        onChange(iso);
      }
      onBlur?.(e);
    };

    const openPicker = () => {
      const el = pickerRef.current;
      if (!el) return;
      try {
        (el as HTMLInputElement & { showPicker?: () => void }).showPicker?.();
      } catch {
        el.focus();
        el.click();
      }
    };

    return (
      <div className={cn('relative', className)}>
        <Input
          ref={ref}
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
              type="button"
              onClick={openPicker}
              className="absolute right-1 top-1/2 -translate-y-1/2 p-1.5 rounded text-textSoft hover:text-text hover:bg-surfaceHover"
              aria-label="Choisir dans le calendrier"
              title="Choisir dans le calendrier"
            >
              <Calendar className="w-4 h-4" aria-hidden="true" />
            </button>
            <input
              ref={pickerRef}
              type="date"
              tabIndex={-1}
              aria-hidden="true"
              className="absolute right-0 bottom-0 w-0 h-0 opacity-0 pointer-events-none"
              value={normalizeDateValue(value) ?? ''}
              min={min}
              max={max}
              onChange={e => {
                const v = e.target.value;
                if (isValidIsoDate(v)) {
                  setText(isoToFr(v));
                  onChange(v);
                }
              }}
            />
          </>
        )}
      </div>
    );
  }
);

DateInput.displayName = 'DateInput';
