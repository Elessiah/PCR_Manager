import React, { useId } from 'react';
import { AlertCircle } from 'lucide-react';
import { cn } from '../../lib/cn';

const controlBase =
  'w-full rounded border bg-surface text-text placeholder:text-textSoft focus:outline-hidden focus:ring-2 disabled:opacity-60 disabled:cursor-not-allowed';
const controlOk = 'border-border focus:border-accent focus:ring-accentSoft';
const controlInvalid = 'border-danger focus:border-danger focus:ring-dangerBg';

type FieldProps = React.HTMLAttributes<HTMLDivElement>;

export const Field = React.forwardRef<HTMLDivElement, FieldProps>(
  ({ className, ...props }, ref) => (
    <div ref={ref} className={cn('flex flex-col gap-1.5', className)} {...props} />
  )
);

Field.displayName = 'Field';

interface LabelProps extends React.LabelHTMLAttributes<HTMLLabelElement> {
  required?: boolean;
}

export const Label = React.forwardRef<HTMLLabelElement, LabelProps>(
  ({ className, required, children, ...props }, ref) => (
    <label
      ref={ref}
      className={cn('text-xs font-medium text-textMuted', className)}
      {...props}
    >
      {children}
      {required && <span className="text-danger ml-0.5" aria-hidden="true">*</span>}
    </label>
  )
);

Label.displayName = 'Label';

/** Texte d'aide sous un champ (format attendu, exemple). */
export function FieldHint({ children, id, className }: { children: React.ReactNode; id?: string; className?: string }) {
  return <p id={id} className={cn('text-[11px] leading-snug text-textSoft', className)}>{children}</p>;
}

/** Message d'erreur sous un champ. */
export function FieldError({ children, id, className }: { children: React.ReactNode; id?: string; className?: string }) {
  if (!children) return null;
  return (
    <p id={id} role="alert" className={cn('flex items-start gap-1 text-xs leading-snug text-danger', className)}>
      <AlertCircle className="w-3.5 h-3.5 mt-px shrink-0" aria-hidden="true" />
      <span>{children}</span>
    </p>
  );
}

interface FormFieldProps {
  label: React.ReactNode;
  required?: boolean;
  /** Aide permanente : format attendu + exemple. Masquée quand une erreur s'affiche. */
  hint?: React.ReactNode;
  /** Message d'erreur (null/undefined = pas d'erreur). */
  error?: React.ReactNode;
  className?: string;
  /** Un seul contrôle (Input, Select, DateInput…) : id / aria-* / invalid y sont injectés automatiquement. */
  children: React.ReactElement;
}

/**
 * Champ complet : libellé (+ astérisque si obligatoire), contrôle, aide ou erreur.
 *
 * <FormField label="Date de naissance" hint="Ex. 15/03/1985" error={errors.dateNaissance}>
 *   <DateInput value={dateNaissance} onChange={setDateNaissance} />
 * </FormField>
 */
export function FormField({ label, required, hint, error, className, children }: FormFieldProps) {
  const autoId = useId();
  const id = (children.props as { id?: string }).id ?? autoId;
  const hintId = `${id}-hint`;
  const errorId = `${id}-error`;
  const describedBy = error ? errorId : hint ? hintId : undefined;
  const control = React.cloneElement(children as React.ReactElement<Record<string, unknown>>, {
    id,
    'aria-invalid': error ? true : undefined,
    'aria-describedby': describedBy,
    'aria-required': required || undefined,
    invalid: Boolean(error),
  });
  return (
    <Field className={className}>
      <Label htmlFor={id} required={required}>{label}</Label>
      {control}
      {error ? <FieldError id={errorId}>{error}</FieldError> : hint ? <FieldHint id={hintId}>{hint}</FieldHint> : null}
    </Field>
  );
}

/** Bandeau d'erreur global d'un formulaire (erreur renvoyée par le backend, etc.). */
export function FormError({ children, className }: { children?: React.ReactNode; className?: string }) {
  if (!children) return null;
  return (
    <div role="alert" className={cn('flex items-start gap-2 p-3 rounded border border-dangerBorder bg-dangerBg text-sm text-danger', className)}>
      <AlertCircle className="w-4 h-4 mt-0.5 shrink-0" aria-hidden="true" />
      <div className="leading-snug">{children}</div>
    </div>
  );
}

interface InputProps extends React.InputHTMLAttributes<HTMLInputElement> {
  invalid?: boolean;
}

export const Input = React.forwardRef<HTMLInputElement, InputProps>(
  ({ className, invalid, ...props }, ref) => (
    <input
      ref={ref}
      // Saisie automatique de WebView2 désactivée par défaut (lot W5) : rien n'est gardé en
      // clair dans le profil (`EBWebView\Default\Web Data`), hors SQLCipher.
      autoComplete="off"
      className={cn('h-9 px-3', controlBase, invalid ? controlInvalid : controlOk, className)}
      {...props}
    />
  )
);

Input.displayName = 'Input';

interface SelectProps extends React.SelectHTMLAttributes<HTMLSelectElement> {
  invalid?: boolean;
}

export const Select = React.forwardRef<HTMLSelectElement, SelectProps>(
  ({ className, invalid, ...props }, ref) => (
    <select
      ref={ref}
      className={cn('h-9 px-3', controlBase, invalid ? controlInvalid : controlOk, className)}
      {...props}
    />
  )
);

Select.displayName = 'Select';

interface TextareaProps extends React.TextareaHTMLAttributes<HTMLTextAreaElement> {
  invalid?: boolean;
}

export const Textarea = React.forwardRef<HTMLTextAreaElement, TextareaProps>(
  ({ className, invalid, ...props }, ref) => (
    <textarea
      ref={ref}
      autoComplete="off"
      className={cn('px-3 py-2', controlBase, invalid ? controlInvalid : controlOk, className)}
      {...props}
    />
  )
);

Textarea.displayName = 'Textarea';
