import { describe, it, expect, vi } from 'vitest';
import { useState } from 'react';
import { render, screen, fireEvent } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { DateInput } from '../DateInput';
import { FormField } from '../FormField';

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
