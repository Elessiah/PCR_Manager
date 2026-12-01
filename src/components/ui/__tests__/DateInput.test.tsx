import { describe, it, expect, vi } from 'vitest';
import { useState } from 'react';
import { render, screen, fireEvent, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { DateInput } from '../DateInput';
import { FormField } from '../FormField';
import { validateDate } from '../../../lib/dates';

function Harness({ initial = '', onValue }: { initial?: string; onValue?: (v: string) => void }) {
  const [v, setV] = useState(initial);
  return (
    <>
      <DateInput aria-label="date" value={v} onChange={x => { setV(x); onValue?.(x); }} />
      <output data-testid="value">{v}</output>
    </>
  );
}

describe('DateInput', () => {
  it('affiche une valeur ISO au format JJ/MM/AAAA', () => {
    render(<Harness initial="1985-03-15" />);
    expect(screen.getByLabelText('date')).toHaveValue('15/03/1985');
  });

  it('insère les « / » et émet l\'ISO une fois la date complète', async () => {
    render(<Harness />);
    await userEvent.type(screen.getByLabelText('date'), '15031985');
    expect(screen.getByLabelText('date')).toHaveValue('15/03/1985');
    expect(screen.getByTestId('value')).toHaveTextContent('1985-03-15');
  });

  it('jour et mois ne sont jamais inversés', async () => {
    render(<Harness />);
    await userEvent.type(screen.getByLabelText('date'), '03042020');
    expect(screen.getByTestId('value')).toHaveTextContent('2020-04-03');
  });

  it('émet le texte brut tant que la saisie est incomplète', async () => {
    render(<Harness />);
    await userEvent.type(screen.getByLabelText('date'), '1503');
    expect(screen.getByTestId('value')).toHaveTextContent('15/03');
  });

  it('normalise une année sur 2 chiffres à la sortie du champ', async () => {
    render(<Harness />);
    const input = screen.getByLabelText('date');
    await userEvent.type(input, '1/3/85');
    fireEvent.blur(input);
    expect(input).toHaveValue('01/03/1985');
    expect(screen.getByTestId('value')).toHaveTextContent('1985-03-01');
  });

  it('émet une chaîne vide quand on efface', async () => {
    const onValue = vi.fn();
    render(<Harness initial="2024-01-01" onValue={onValue} />);
    await userEvent.clear(screen.getByLabelText('date'));
    expect(onValue).toHaveBeenLastCalledWith('');
  });
});

/** Champ date + message de validateDate, comme dans les formulaires de l'app. */
function ValidatedHarness() {
  const [v, setV] = useState('');
  const err = validateDate(v, { label: 'La date' });
  return (
    <FormField label="Date" error={err}>
      <DateInput value={v} onChange={setV} />
    </FormField>
  );
}

describe('DateInput + validateDate : messages explicites', () => {
  it('« 03251985 » (format US) → jour et mois semblent inversés, propose 25/03/1985', async () => {
    render(<ValidatedHarness />);
    await userEvent.type(screen.getByLabelText('Date'), '03251985');
    expect(screen.getByLabelText('Date')).toHaveValue('03/25/1985');
    expect(screen.getByRole('alert')).toHaveTextContent('Jour et mois semblent inversés — saisissez 25/03/1985');
  });

  it('« 31/04/2024 » → n\'existe pas dans le calendrier', async () => {
    render(<ValidatedHarness />);
    await userEvent.type(screen.getByLabelText('Date'), '31/04/2024');
    expect(screen.getByRole('alert')).toHaveTextContent("n'existe pas");
  });

  it('« 15/03 » → incomplète', async () => {
    render(<ValidatedHarness />);
    await userEvent.type(screen.getByLabelText('Date'), '1503');
    expect(screen.getByRole('alert')).toHaveTextContent('incomplète');
  });

  it('date valide → aucun message', async () => {
    render(<ValidatedHarness />);
    await userEvent.type(screen.getByLabelText('Date'), '29022024');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
  });
});

describe('DateInput — calendrier et synchronisation', () => {
  it('le calendrier (input date caché) émet l\'ISO et affiche JJ/MM/AAAA', () => {
    const onValue = vi.fn();
    const { container } = render(<Harness onValue={onValue} />);
    const picker = container.querySelector('input[type="date"]') as HTMLInputElement;
    expect(picker).toHaveAttribute('aria-hidden', 'true');
    expect(screen.getByRole('button', { name: 'Choisir dans le calendrier' })).toBeInTheDocument();

    fireEvent.change(picker, { target: { value: '2024-05-20' } });
    expect(onValue).toHaveBeenLastCalledWith('2024-05-20');
    expect(screen.getByLabelText('date')).toHaveValue('20/05/2024');
    expect(screen.getByTestId('value')).toHaveTextContent('2024-05-20');
  });

  it('le bouton calendrier ouvre le sélecteur natif sans modifier la valeur', async () => {
    const onValue = vi.fn();
    const { container } = render(<Harness initial="2024-01-01" onValue={onValue} />);
    const picker = container.querySelector('input[type="date"]') as HTMLInputElement & { showPicker?: () => void };
    picker.showPicker = vi.fn();
    await userEvent.click(screen.getByRole('button', { name: 'Choisir dans le calendrier' }));
    expect(picker.showPicker).toHaveBeenCalled();
    expect(picker).toHaveValue('2024-01-01');
    expect(onValue).not.toHaveBeenCalled();
  });

  it('pas de bouton calendrier si showPicker=false ou désactivé', () => {
    const { rerender } = render(<DateInput aria-label="d" value="" onChange={() => {}} showPicker={false} />);
    expect(screen.queryByRole('button', { name: 'Choisir dans le calendrier' })).not.toBeInTheDocument();
    rerender(<DateInput aria-label="d" value="" onChange={() => {}} disabled />);
    expect(screen.queryByRole('button', { name: 'Choisir dans le calendrier' })).not.toBeInTheDocument();
  });

  it('se resynchronise quand la valeur change de l\'extérieur (reset / préremplissage)', async () => {
    function ResetHarness() {
      const [v, setV] = useState('2024-03-15');
      return (
        <>
          <DateInput aria-label="date" value={v} onChange={setV} />
          <button type="button" onClick={() => setV('')}>reset</button>
          <button type="button" onClick={() => setV('2025-12-31')}>prefill</button>
        </>
      );
    }
    render(<ResetHarness />);
    const input = screen.getByLabelText('date');
    expect(input).toHaveValue('15/03/2024');

    // La resynchronisation passe par un useEffect (un rendu plus tard) : on attend.
    await userEvent.click(screen.getByRole('button', { name: 'reset' }));
    await waitFor(() => expect(input).toHaveValue(''));

    await userEvent.click(screen.getByRole('button', { name: 'prefill' }));
    await waitFor(() => expect(input).toHaveValue('31/12/2025'));

    // Une saisie partielle en cours puis un reset externe vide bien le champ.
    await userEvent.clear(input);
    await userEvent.type(input, '1503');
    expect(input).toHaveValue('15/03');
    await userEvent.click(screen.getByRole('button', { name: 'reset' }));
    await waitFor(() => expect(input).toHaveValue(''));
  });

  it('ne remplace pas la saisie de l\'utilisateur quand la valeur émise est identique (15/3/2024 reste lisible)', async () => {
    render(<Harness />);
    const input = screen.getByLabelText('date');
    await userEvent.type(input, '15/3/2024');
    expect(screen.getByTestId('value')).toHaveTextContent('2024-03-15');
    expect(input).toHaveValue('15/3/2024');
    fireEvent.blur(input);
    expect(input).toHaveValue('15/03/2024');
  });
});

describe('FormField', () => {
  it('relie libellé, aide et erreur au contrôle', () => {
    const { rerender } = render(
      <FormField label="Date de naissance" required hint="Ex. 15/03/1985">
        <DateInput value="" onChange={() => {}} />
      </FormField>,
    );
    const input = screen.getByLabelText(/Date de naissance/);
    expect(screen.getByText('Ex. 15/03/1985')).toBeInTheDocument();
    expect(input).not.toHaveAttribute('aria-invalid');

    rerender(
      <FormField label="Date de naissance" required hint="Ex. 15/03/1985" error="Date incomplète">
        <DateInput value="" onChange={() => {}} />
      </FormField>,
    );
    expect(screen.getByRole('alert')).toHaveTextContent('Date incomplète');
    expect(screen.queryByText('Ex. 15/03/1985')).not.toBeInTheDocument();
    expect(screen.getByLabelText(/Date de naissance/)).toHaveAttribute('aria-invalid', 'true');
    expect(screen.getByLabelText(/Date de naissance/)).toHaveClass('border-danger');
  });
});

describe('DateInput — valeurs enregistrées dans un ancien format (lot B)', () => {
  it('DateInput_legacyYearFirstValue_displaysFrAndEmitsIso', async () => {
    const onValue = vi.fn();
    render(<Harness initial="2016/11/02" onValue={onValue} />);
    expect(screen.getByLabelText('date')).toHaveValue('02/11/2016');
    await waitFor(() => expect(onValue).toHaveBeenLastCalledWith('2016-11-02'));
  });

  it('DateInput_isoWithTimeValue_displaysFrAndEmitsIso', async () => {
    const onValue = vi.fn();
    render(<Harness initial="1976-04-12 00:00:00" onValue={onValue} />);
    expect(screen.getByLabelText('date')).toHaveValue('12/04/1976');
    await waitFor(() => expect(screen.getByTestId('value')).toHaveTextContent('1976-04-12'));
  });

  it('DateInput_unreadableStoredValue_shownRawWithoutEmit', () => {
    const onValue = vi.fn();
    render(<Harness initial="abc" onValue={onValue} />);
    expect(screen.getByLabelText('date')).toHaveValue('abc');
    expect(onValue).not.toHaveBeenCalled();
  });

  it('DateInput_typedCharByChar_isoOnlyOnceYearComplete', async () => {
    const onValue = vi.fn();
    render(<Harness onValue={onValue} />);
    const input = screen.getByLabelText('date');
    await userEvent.type(input, '1503198');
    expect(onValue.mock.calls.map(c => c[0])).toEqual(['1', '15', '15/0', '15/03', '15/03/1', '15/03/19', '15/03/198']);
    await userEvent.type(input, '5');
    expect(onValue).toHaveBeenLastCalledWith('1985-03-15');
  });

  it('DateInput_typedBeyondTenChars_staysTenChars', async () => {
    render(<Harness />);
    const input = screen.getByLabelText('date');
    await userEvent.type(input, '150319851234');
    expect(input).toHaveValue('15/03/1985');
    expect(screen.getByTestId('value')).toHaveTextContent('1985-03-15');
  });

  it('DateInput_typedInvalidDay_frenchValidationMessage', async () => {
    render(<Harness />);
    await userEvent.type(screen.getByLabelText('date'), '31022024');
    const v = screen.getByTestId('value').textContent ?? '';
    expect(validateDate(v)).toMatch(/n'existe pas dans le calendrier/);
  });

  it('DateInput_pastedYearFirst_emitsIsoAndShowsFrOnBlur', async () => {
    render(<Harness />);
    const input = screen.getByLabelText('date');
    input.focus();
    await userEvent.paste('2016/11/02');
    await waitFor(() => expect(screen.getByTestId('value')).toHaveTextContent('2016-11-02'));
    fireEvent.blur(input);
    expect(input).toHaveValue('02/11/2016');
  });
  it('DateInput_pastedYearFirstThenBackspaced_neSeMasquePas', async () => {
    render(<Harness />);
    const input = screen.getByLabelText('date');
    input.focus();
    await userEvent.paste('2016/11/02');
    await userEvent.keyboard('{Backspace>7/}');
    expect(input).toHaveValue('201');
  });

  it('DateInput_yearFirstJourIncomplet_nEmetPasLIso', async () => {
    const onValue = vi.fn();
    render(<Harness onValue={onValue} />);
    const input = screen.getByLabelText('date');
    input.focus();
    await userEvent.paste('2016/11/2');
    expect(onValue).toHaveBeenLastCalledWith('2016/11/2');
  });

  it('DateInput_valeurHeritee_emetUneFoisLIso', () => {
    const onChange = vi.fn();
    render(<DateInput aria-label="date" value="2016/11/02" onChange={onChange} />);
    expect(screen.getByLabelText('date')).toHaveValue('02/11/2016');
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenCalledWith('2016-11-02');
  });

  it('DateInput_boutonCalendrier_atteignableAuClavier', () => {
    render(<DateInput aria-label="date" value="" onChange={() => {}} />);
    expect(screen.getByRole('button', { name: 'Choisir dans le calendrier' })).not.toHaveAttribute('tabindex', '-1');
  });
});
