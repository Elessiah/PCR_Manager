// Saisie d'une date de formation aux appareils (lot G) : JJ/MM/AAAA, date du jour par défaut,
// obligatoire, jamais dans le futur (décisions de l'utilisateur). Le backend refait les mêmes
// contrôles.

import { useEffect, useId, useRef, useState, type FormEvent, type KeyboardEvent } from 'react';
import { Button } from '../../components/ui/Button';
import { DateInput, FormError, FormField } from '../../components/ui';
import { todayIso, validateDate } from '../../lib/dates';
import { getErrorMessage } from '../../lib/errors';

/** Message d'erreur de la date saisie, ou null. */
export function erreurDateFormation(date: string): string | null {
  return validateDate(date, { label: 'La date de formation', required: true, notFuture: true });
}

interface Props {
  /** Date déjà enregistrée (modification) ; sinon date du jour. */
  initiale?: string | null;
  /** Texte du bouton d'enregistrement. */
  libelleBouton?: string;
  /** Précise le bouton pour un lecteur d'écran (ex. appareil concerné). */
  contexte?: string;
  /** Message d'erreur supplémentaire avant l'envoi (ex. aucun travailleur coché), ou null. */
  verifier?: () => string | null;
  /** Place le focus dans le champ date à l'ouverture (défaut : oui). */
  autoFocus?: boolean;
  onSubmit: (dateIso: string) => Promise<void>;
  onCancel: () => void;
}

export default function SaisieDateFormation({ initiale, libelleBouton = 'Enregistrer', contexte, verifier, autoFocus = true, onSubmit, onCancel }: Props) {
  const [date, setDate] = useState(() => initiale || todayIso());
  const [erreurDate, setErreurDate] = useState<string | null>(null);
  const [erreur, setErreur] = useState<string | null>(null);
  const [enCours, setEnCours] = useState(false);
  const id = useId();
  const dateRef = useRef<HTMLInputElement>(null);

  // Ouverture au clavier : le focus arrive dans le champ date (sinon il reste sur un bouton disparu).
  useEffect(() => {
    if (autoFocus) dateRef.current?.focus();
  }, [autoFocus]);

  // Échap annule la saisie (sauf pendant l'enregistrement).
  const surTouche = (e: KeyboardEvent<HTMLFormElement>) => {
    if (e.key === 'Escape' && !enCours) {
      e.stopPropagation();
      onCancel();
    }
  };

  const enregistrer = async (e: FormEvent) => {
    e.preventDefault();
    if (enCours) return;
    const errDate = erreurDateFormation(date);
    setErreurDate(errDate);
    if (errDate) {
      document.getElementById(`${id}-date`)?.focus();
      return;
    }
    const errAutre = verifier?.() ?? null;
    setErreur(errAutre);
    if (errAutre) return;
    setEnCours(true);
    try {
      await onSubmit(date);
    } catch (err) {
      setErreur(getErrorMessage(err, "Impossible d'enregistrer la formation"));
    } finally {
      setEnCours(false);
    }
  };

  return (
    <form noValidate onSubmit={enregistrer} onKeyDown={surTouche} className="espace-y-3" data-testid="saisie-formation">
      <FormField label="Date de formation" required hint="JJ/MM/AAAA, ex. 15/03/2025" error={erreurDate}>
        <DateInput
          ref={dateRef}
          id={`${id}-date`}
          value={date}
          max={todayIso()}
          onChange={(v) => {
            setDate(v);
            if (erreurDate) setErreurDate(erreurDateFormation(v));
          }}
        />
      </FormField>
      <FormError>{erreur}</FormError>
      <div className="flex gap-2 justify-end">
        <Button type="button" variant="ghost" size="sm" onClick={onCancel} disabled={enCours}>
          Annuler
        </Button>
        <Button type="submit" variant="primary" size="sm" disabled={enCours} aria-label={contexte ? `${libelleBouton} : ${contexte}` : undefined}>
          {enCours ? 'Enregistrement…' : libelleBouton}
        </Button>
      </div>
    </form>
  );
}
