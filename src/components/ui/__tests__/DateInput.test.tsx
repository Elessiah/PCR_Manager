import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { useEffect, useLayoutEffect, useState } from 'react';
import { act, render, screen, fireEvent, waitFor } from '@testing-library/react';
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

    // La resynchronisation se fait pendant le rendu (voir « synchronisation dans le rendu » plus bas).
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

/** Champ date borné, dans un formulaire (Entrée ne doit jamais l'envoyer). */
function CalHarness({ initial = '', min, max, onValue, onSubmit }: {
  initial?: string; min?: string; max?: string; onValue?: (v: string) => void; onSubmit?: () => void;
}) {
  const [v, setV] = useState(initial);
  return (
    <form onSubmit={e => { e.preventDefault(); onSubmit?.(); }}>
      <DateInput aria-label="date" value={v} min={min} max={max} onChange={x => { setV(x); onValue?.(x); }} />
      <output data-testid="value">{v}</output>
      <button type="button">ailleurs</button>
    </form>
  );
}

const ouvrir = () => userEvent.click(screen.getByRole('button', { name: 'Choisir dans le calendrier' }));
const jour = (nom: string) => screen.getByRole('button', { name: nom });

describe('DateInput — calendrier intégré (lot J : anciens macOS sans showPicker)', () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-12-05T10:00:00'));
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('ouvrir_clic_afficheLeMoisDeLaValeurAvecLeJourSelectionne', async () => {
    render(<CalHarness initial="2024-05-20" />);
    await ouvrir();
    expect(screen.getByRole('dialog', { name: 'Calendrier' })).toBeInTheDocument();
    expect(screen.getByRole('combobox', { name: 'Mois' })).toHaveValue('4');
    expect(screen.getByRole('combobox', { name: 'Année' })).toHaveValue('2024');
    expect(screen.getByRole('gridcell', { selected: true })).toHaveTextContent('20');
    expect(jour('lundi 20 mai 2024')).toHaveFocus();
    expect(screen.getByRole('button', { name: 'Choisir dans le calendrier' })).toHaveAttribute('aria-expanded', 'true');
  });

  it('ouvrir_valeurVide_ouvreSurAujourdhuiMarqueAriaCurrent', async () => {
    render(<CalHarness />);
    await ouvrir();
    expect(jour('samedi 5 décembre 2026')).toHaveFocus();
    expect(jour('samedi 5 décembre 2026')).toHaveAttribute('aria-current', 'date');
  });

  it('ouvrir_aujourdhuiApresLeMax_focusSurLeMax', async () => {
    render(<CalHarness max="2026-11-10" />);
    await ouvrir();
    expect(jour('mardi 10 novembre 2026')).toHaveFocus();
  });

  it('choisir_clicSurUnJour_emetLIsoAfficheJJMMAAAAFermeEtRendLeFocus', async () => {
    const onValue = vi.fn();
    render(<CalHarness initial="2024-05-20" onValue={onValue} />);
    await ouvrir();
    await userEvent.click(jour('mardi 14 mai 2024'));
    expect(onValue).toHaveBeenLastCalledWith('2024-05-14');
    expect(screen.getByLabelText('date')).toHaveValue('14/05/2024');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Choisir dans le calendrier' })).toHaveFocus();
  });

  it('choisir_jourApresLeMax_nonSelectionnableEtResteOuvert', async () => {
    const onValue = vi.fn();
    render(<CalHarness initial="2026-12-01" max="2026-12-05" onValue={onValue} />);
    await ouvrir();
    expect(jour('dimanche 6 décembre 2026')).toHaveAttribute('aria-disabled', 'true');
    await userEvent.click(jour('dimanche 6 décembre 2026'));
    expect(onValue).not.toHaveBeenCalled();
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });

  it('choisir_jourAvantLeMin_nonSelectionnable', async () => {
    const onValue = vi.fn();
    render(<CalHarness initial="2026-12-10" min="2026-12-08" onValue={onValue} />);
    await ouvrir();
    await userEvent.click(jour('lundi 7 décembre 2026'));
    expect(onValue).not.toHaveBeenCalled();
  });

  it('clavier_fleches_deplacentDUnJourEtDUneSemaine', async () => {
    render(<CalHarness initial="2024-05-15" />);
    await ouvrir();
    await userEvent.keyboard('{ArrowRight}');
    expect(jour('jeudi 16 mai 2024')).toHaveFocus();
    await userEvent.keyboard('{ArrowDown}');
    expect(jour('jeudi 23 mai 2024')).toHaveFocus();
    await userEvent.keyboard('{ArrowLeft}');
    expect(jour('mercredi 22 mai 2024')).toHaveFocus();
    await userEvent.keyboard('{ArrowUp}');
    expect(jour('mercredi 15 mai 2024')).toHaveFocus();
  });

  it('clavier_flecheVersLeMoisSuivant_changeDeMois', async () => {
    render(<CalHarness initial="2024-05-31" />);
    await ouvrir();
    await userEvent.keyboard('{ArrowRight}');
    expect(jour('samedi 1 juin 2024')).toHaveFocus();
    expect(screen.getByRole('combobox', { name: 'Mois' })).toHaveValue('5');
  });

  it('clavier_pageUpPageDown_changentDeMois_majChangeDAnnee', async () => {
    render(<CalHarness initial="2024-05-15" />);
    await ouvrir();
    await userEvent.keyboard('{PageDown}');
    expect(jour('samedi 15 juin 2024')).toHaveFocus();
    await userEvent.keyboard('{PageUp}{PageUp}');
    expect(jour('lundi 15 avril 2024')).toHaveFocus();
    await userEvent.keyboard('{Shift>}{PageUp}{/Shift}');
    expect(jour('samedi 15 avril 2023')).toHaveFocus();
  });

  it('clavier_debutFin_vontAuLundiEtAuDimanche', async () => {
    render(<CalHarness initial="2024-05-15" />);
    await ouvrir();
    await userEvent.keyboard('{Home}');
    expect(jour('lundi 13 mai 2024')).toHaveFocus();
    await userEvent.keyboard('{End}');
    expect(jour('dimanche 19 mai 2024')).toHaveFocus();
  });

  it('clavier_entreeSurLeJourActif_choisitSansEnvoyerLeFormulaire', async () => {
    const onSubmit = vi.fn();
    render(<CalHarness initial="2024-05-15" onSubmit={onSubmit} />);
    await ouvrir();
    await userEvent.keyboard('{ArrowRight}{Enter}');
    expect(screen.getByTestId('value')).toHaveTextContent('2024-05-16');
    expect(onSubmit).not.toHaveBeenCalled();
  });

  it('echap_fermeRendLeFocusEtNeRemontePasALaModale', async () => {
    const surFenetre = vi.fn();
    const surEchap = (e: KeyboardEvent) => { if (e.key === 'Escape') surFenetre(); };
    window.addEventListener('keydown', surEchap);
    render(<CalHarness initial="2024-05-15" />);
    await ouvrir();
    await userEvent.keyboard('{Escape}');
    window.removeEventListener('keydown', surEchap);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Choisir dans le calendrier' })).toHaveFocus();
    expect(surFenetre).not.toHaveBeenCalled();
  });

  it('clicExterieur_fermeSansDeplacerLeFocus', async () => {
    render(<CalHarness initial="2024-05-15" />);
    await ouvrir();
    fireEvent.mouseDown(document.body);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('clicInterieur_resteOuvert', async () => {
    render(<CalHarness initial="2024-05-15" />);
    await ouvrir();
    fireEvent.mouseDown(screen.getByRole('grid'));
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });

  it('navigation_boutonsMoisPrecedentSuivant', async () => {
    render(<CalHarness initial="2024-01-15" />);
    await ouvrir();
    await userEvent.click(screen.getByRole('button', { name: 'Mois précédent' }));
    expect(screen.getByRole('combobox', { name: 'Année' })).toHaveValue('2023');
    expect(screen.getByRole('combobox', { name: 'Mois' })).toHaveValue('11');
    await userEvent.click(screen.getByRole('button', { name: 'Mois suivant' }));
    await userEvent.click(screen.getByRole('button', { name: 'Mois suivant' }));
    expect(screen.getByRole('combobox', { name: 'Mois' })).toHaveValue('1');
  });

  it('navigation_listeDesAnnees_sauteDAnneeEnGardantLeMois', async () => {
    render(<CalHarness />);
    await ouvrir();
    await userEvent.selectOptions(screen.getByRole('combobox', { name: 'Année' }), '1985');
    await userEvent.selectOptions(screen.getByRole('combobox', { name: 'Mois' }), '2');
    await userEvent.click(jour('vendredi 15 mars 1985'));
    expect(screen.getByTestId('value')).toHaveTextContent('1985-03-15');
  });

  it('aujourdhui_bouton_choisitLaDateDuJour', async () => {
    render(<CalHarness initial="2024-05-15" />);
    await ouvrir();
    await userEvent.click(screen.getByRole('button', { name: "Aujourd'hui" }));
    expect(screen.getByTestId('value')).toHaveTextContent('2026-12-05');
  });

  it('aujourdhui_horsBornes_desactive', async () => {
    render(<CalHarness max="2026-01-01" />);
    await ouvrir();
    expect(screen.getByRole('button', { name: "Aujourd'hui" })).toBeDisabled();
  });

  it('fermer_bouton_fermeEtRendLeFocus', async () => {
    render(<CalHarness />);
    await ouvrir();
    await userEvent.click(screen.getByRole('button', { name: 'Fermer' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Choisir dans le calendrier' })).toHaveFocus();
  });

  it('bascule_secondClicSurLeBouton_ferme', async () => {
    render(<CalHarness />);
    await ouvrir();
    await ouvrir();
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('desactive_pendantLOuverture_fermeLeCalendrier', async () => {
    const { rerender } = render(<DateInput aria-label="d" value="" onChange={() => {}} />);
    await ouvrir();
    rerender(<DateInput aria-label="d" value="" onChange={() => {}} disabled />);
    rerender(<DateInput aria-label="d" value="" onChange={() => {}} />);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('saisie_toujoursPossible_sansChampDateNatif', async () => {
    const { container } = render(<CalHarness />);
    expect(container.querySelector('input[type="date"]')).toBeNull();
    await userEvent.type(screen.getByLabelText('date'), '15031985');
    expect(screen.getByTestId('value')).toHaveTextContent('1985-03-15');
  });
});

describe('DateInput — calendrier : corrections de la revue (lot J)', () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-12-05T10:00:00'));
  });
  afterEach(() => {
    vi.useRealTimers();
    vi.restoreAllMocks();
  });

  it('navigation_avantLAnnee1900_resteBorneeSansBloquer', async () => {
    render(<CalHarness initial="1900-01-05" />);
    await ouvrir();
    await userEvent.keyboard('{PageUp}');
    expect(jour('lundi 1 janvier 1900')).toHaveFocus();
    expect(screen.getByRole('button', { name: 'Mois précédent' })).toBeDisabled();
  });

  it('navigation_moisDuMax_boutonMoisSuivantDesactive', async () => {
    render(<CalHarness max="2026-12-05" />);
    await ouvrir();
    expect(screen.getByRole('button', { name: 'Mois suivant' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Mois précédent' })).toBeEnabled();
  });

  it('clavier_versUnJourApresLeMax_focusResteSurLeMax', async () => {
    render(<CalHarness max="2026-12-05" />);
    await ouvrir();
    await userEvent.keyboard('{ArrowRight}');
    expect(jour('samedi 5 décembre 2026')).toHaveFocus();
  });

  it('focusPerdu_apresChangementDeMois_revientAuJourActif', async () => {
    render(<CalHarness initial="2024-05-15" />);
    await ouvrir();
    (document.activeElement as HTMLElement).blur();
    // Safari : le bouton cliqué ne prend pas le focus.
    fireEvent.click(screen.getByRole('button', { name: 'Mois précédent' }));
    expect(jour('lundi 15 avril 2024')).toHaveFocus();
  });

  it('echap_focusPerdu_fermeLeCalendrierSansFermerLaModale', async () => {
    const surFenetre = vi.fn();
    const surEchap = (e: KeyboardEvent) => { if (e.key === 'Escape') surFenetre(); };
    window.addEventListener('keydown', surEchap);
    render(<CalHarness initial="2024-05-15" />);
    await ouvrir();
    (document.activeElement as HTMLElement).blur();
    fireEvent.keyDown(document.body, { key: 'Escape' });
    window.removeEventListener('keydown', surEchap);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(surFenetre).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Choisir dans le calendrier' })).toHaveFocus();
  });

  it('echap_focusRevenuDansLeChamp_fermeLeCalendrierEtLaisseLeFocusAuChamp', async () => {
    const surFenetre = vi.fn();
    const surEchap = (e: KeyboardEvent) => { if (e.key === 'Escape') surFenetre(); };
    window.addEventListener('keydown', surEchap);
    render(<CalHarness initial="2024-05-15" />);
    await ouvrir();
    await userEvent.click(screen.getByLabelText('date'));
    await userEvent.keyboard('{Escape}');
    window.removeEventListener('keydown', surEchap);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(surFenetre).not.toHaveBeenCalled();
    expect(screen.getByLabelText('date')).toHaveFocus();
  });

  it('saisiePendantLOuverture_leCalendrierAfficheLeMoisTape', async () => {
    render(<CalHarness />);
    await ouvrir();
    const input = screen.getByLabelText('date');
    await userEvent.click(input);
    await userEvent.type(input, '15031985');
    expect(screen.getByRole('combobox', { name: 'Année' })).toHaveValue('1985');
    expect(screen.getByRole('combobox', { name: 'Mois' })).toHaveValue('2');
    expect(screen.getByRole('gridcell', { selected: true })).toHaveTextContent('15');
    expect(input).toHaveFocus();
  });

  it('choisir_appelleOnBlurApresOnChange', async () => {
    const appels: string[] = [];
    render(<DateInput aria-label="date" value="" onChange={v => appels.push(`change:${v}`)} onBlur={() => appels.push('blur')} />);
    await ouvrir();
    await userEvent.click(jour('mardi 1 décembre 2026'));
    expect(appels).toEqual(['change:2026-12-01', 'blur']);
  });

  it('defilement_champSortiDeLaVue_fermeLeCalendrier', async () => {
    render(<CalHarness initial="2024-05-15" />);
    await ouvrir();
    const zone = screen.getByLabelText('date').parentElement as HTMLElement;
    vi.spyOn(zone, 'getBoundingClientRect').mockReturnValue({
      top: window.innerHeight + 50, bottom: window.innerHeight + 80, left: 0, right: 100, width: 100, height: 30, x: 0, y: 0, toJSON: () => ({}),
    } as DOMRect);
    fireEvent.scroll(window);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('defilement_champToujoursVisible_resteOuvert', async () => {
    render(<CalHarness initial="2024-05-15" />);
    await ouvrir();
    fireEvent.scroll(window);
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });
});

// Safari (macOS) ne donne jamais le focus à un bouton cliqué : au `mousedown`, il le donne au
// premier ancêtre focalisable (ici un panneau d'onglet `tabIndex=0`, comme la fiche appareil),
// sinon il le retire (`relatedTarget` nul). Les tests rejouent cet ordre d'événements à la main.
function CalDansPanneau({ initial = '', onValue }: { initial?: string; onValue?: (v: string) => void }) {
  const [v, setV] = useState(initial);
  return (
    <div role="tabpanel" aria-label="panneau" tabIndex={0}>
      <DateInput aria-label="date" value={v} onChange={x => { setV(x); onValue?.(x); }} />
    </div>
  );
}

/** Déplacement du focus façon Safari : `blur` / `focusout` avec le `relatedTarget` explicite. */
function deplacerFocusSafari(vers: HTMLElement | null) {
  const actif = document.activeElement as HTMLElement | null;
  if (actif && actif !== document.body) {
    fireEvent.blur(actif, { relatedTarget: vers });
    fireEvent.focusOut(actif, { relatedTarget: vers });
  }
  if (vers) vers.focus();
  else actif?.blur();
}

/** Pression puis relâchement façon Safari : `mousedown`, perte de focus éventuelle, `mouseup`, `click`. */
function clicSafari(cible: HTMLElement, focusVers: HTMLElement | null) {
  const nonAnnule = fireEvent.mouseDown(cible);
  // Safari déplace le focus au mousedown (jamais vers le bouton), sauf si la page l'a annulé.
  if (nonAnnule) deplacerFocusSafari(focusVers);
  fireEvent.mouseUp(cible);
  fireEvent.click(cible);
}

describe('DateInput — calendrier : clic sous Safari macOS (hors lot, 07/12/2026)', () => {
  beforeEach(() => {
    vi.useFakeTimers({ toFake: ['Date'] });
    vi.setSystemTime(new Date('2026-12-05T10:00:00'));
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('clicSafari_focusRetire_leJourEstChoisiEtLeCalendrierFerme', async () => {
    const onValue = vi.fn();
    render(<CalHarness initial="2024-05-20" onValue={onValue} />);
    await ouvrir();
    clicSafari(jour('mardi 14 mai 2024'), null);
    expect(onValue).toHaveBeenLastCalledWith('2024-05-14');
    expect(screen.getByLabelText('date')).toHaveValue('14/05/2024');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('clicSafari_champFocaliseQuiPerdLeFocusSansRelatedTarget_leJourEstChoisi', async () => {
    const onValue = vi.fn();
    render(<CalHarness initial="2024-05-20" onValue={onValue} />);
    await ouvrir();
    const input = screen.getByLabelText('date');
    input.focus();
    const cible = jour('mardi 14 mai 2024');
    fireEvent.mouseDown(cible);
    // Le champ perd le focus vers « rien » (relatedTarget nul), comme dans Safari.
    fireEvent.blur(input, { relatedTarget: null });
    fireEvent.focusOut(input, { relatedTarget: null });
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    fireEvent.mouseUp(cible);
    fireEvent.click(cible);
    expect(onValue).toHaveBeenLastCalledWith('2024-05-14');
    expect(input).toHaveValue('14/05/2024');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('champFocalise_clicSurUnJour_garderLaDateChoisieEtOnBlurApresOnChange', async () => {
    const appels: string[] = [];
    function Champ() {
      const [v, setV] = useState('2024-05-20');
      return <DateInput aria-label="date" value={v} onChange={x => { setV(x); appels.push(`change:${x}`); }} onBlur={() => appels.push('blur')} />;
    }
    render(<Champ />);
    await ouvrir();
    const input = screen.getByLabelText('date');
    input.focus();
    appels.length = 0;
    // La pression sur le jour est annulée : le champ garde le focus jusqu'au choix.
    clicSafari(jour('mardi 14 mai 2024'), null);
    expect(input).toHaveValue('14/05/2024');
    expect(appels).toEqual(['change:2024-05-14', 'blur']);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Choisir dans le calendrier' })).toHaveFocus();
  });

  it('clicSafari_dansUnPanneauFocalisable_leJourEstChoisi', async () => {
    const onValue = vi.fn();
    render(<CalDansPanneau initial="2024-05-20" onValue={onValue} />);
    await ouvrir();
    const panneau = screen.getByRole('tabpanel', { name: 'panneau' });
    clicSafari(jour('mardi 14 mai 2024'), panneau);
    expect(onValue).toHaveBeenLastCalledWith('2024-05-14');
    expect(screen.getByLabelText('date')).toHaveValue('14/05/2024');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('pressionSurUnBoutonDuCalendrier_neDeplacePasLeFocus', async () => {
    render(<CalHarness initial="2024-05-20" />);
    await ouvrir();
    expect(fireEvent.mouseDown(jour('mardi 14 mai 2024'))).toBe(false);
    expect(fireEvent.mouseDown(screen.getByRole('button', { name: 'Mois suivant' }))).toBe(false);
    expect(fireEvent.mouseDown(screen.getByRole('button', { name: "Aujourd'hui" }))).toBe(false);
    // La liste garde son ouverture native.
    expect(fireEvent.mouseDown(screen.getByRole('combobox', { name: 'Mois' }))).toBe(true);
  });

  it('listeDesMoisSousSafari_focusVersLePanneau_resteOuvertEtChangeDeMois', async () => {
    const onValue = vi.fn();
    render(<CalDansPanneau initial="2024-05-20" onValue={onValue} />);
    await ouvrir();
    const panneau = screen.getByRole('tabpanel', { name: 'panneau' });
    const liste = screen.getByRole('combobox', { name: 'Mois' });
    // La liste n'annule pas la pression : Safari donne le focus au panneau focalisable.
    expect(fireEvent.mouseDown(liste)).toBe(true);
    deplacerFocusSafari(panneau);
    fireEvent.change(liste, { target: { value: '2' } });
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(liste).toHaveValue('2');
    clicSafari(jour('jeudi 14 mars 2024'), panneau);
    expect(onValue).toHaveBeenLastCalledWith('2024-03-14');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('boutonsMoisSousSafari_dansUnPanneauFocalisable_resteOuvert', async () => {
    render(<CalDansPanneau initial="2024-05-20" />);
    await ouvrir();
    const panneau = screen.getByRole('tabpanel', { name: 'panneau' });
    clicSafari(screen.getByRole('button', { name: 'Mois suivant' }), panneau);
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    expect(screen.getByRole('combobox', { name: 'Mois' })).toHaveValue('5');
  });

  it('toucher_unJour_leChoisit', async () => {
    const onValue = vi.fn();
    render(<CalDansPanneau initial="2024-05-20" onValue={onValue} />);
    await ouvrir();
    const cible = jour('mardi 14 mai 2024');
    fireEvent.touchStart(cible);
    fireEvent.touchEnd(cible);
    clicSafari(cible, screen.getByRole('tabpanel', { name: 'panneau' }));
    expect(onValue).toHaveBeenLastCalledWith('2024-05-14');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('clavier_entreeDansUnPanneauFocalisable_choisitLeJourActif', async () => {
    const onValue = vi.fn();
    render(<CalDansPanneau initial="2024-05-20" onValue={onValue} />);
    await ouvrir();
    await userEvent.keyboard('{ArrowLeft}{Enter}');
    expect(onValue).toHaveBeenLastCalledWith('2024-05-19');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('focusVraimentSorti_horsPression_fermeToujours', async () => {
    render(<CalDansPanneau initial="2024-05-20" />);
    await ouvrir();
    deplacerFocusSafari(screen.getByRole('tabpanel', { name: 'panneau' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('boutonCalendrierSousSafari_calendrierOuvert_leFermeSansLeRouvrir', async () => {
    render(<CalDansPanneau initial="2024-05-20" />);
    await ouvrir();
    const bouton = screen.getByRole('button', { name: 'Choisir dans le calendrier' });
    clicSafari(bouton, screen.getByRole('tabpanel', { name: 'panneau' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(bouton).toHaveFocus();
  });

  it('listeDesMoisSousSafari_apresLeChoix_leFocusRevientAuJourActif', async () => {
    render(<CalDansPanneau initial="2024-05-20" />);
    await ouvrir();
    const liste = screen.getByRole('combobox', { name: 'Mois' });
    fireEvent.mouseDown(liste);
    deplacerFocusSafari(screen.getByRole('tabpanel', { name: 'panneau' }));
    fireEvent.change(liste, { target: { value: '2' } });
    expect((document.activeElement as HTMLElement).getAttribute('data-date')).toBe('2024-03-20');
  });

  it('focusArriveAilleursApresUneListe_fermeLeCalendrier', async () => {
    render(<><CalDansPanneau initial="2024-05-20" /><button type="button">autre</button></>);
    await ouvrir();
    fireEvent.mouseDown(screen.getByRole('combobox', { name: 'Mois' }));
    deplacerFocusSafari(screen.getByRole('tabpanel', { name: 'panneau' }));
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    await new Promise(r => setTimeout(r, 0));
    // Tab depuis le panneau : le focus entre ailleurs sans quitter le calendrier.
    act(() => screen.getByRole('button', { name: 'autre' }).focus());
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('pressionSurUnJour_puisFocusVraimentSorti_fermeLeCalendrier', async () => {
    render(<><CalDansPanneau initial="2024-05-20" /><button type="button">autre</button></>);
    await ouvrir();
    fireEvent.mouseDown(jour('mardi 14 mai 2024'));
    // Seules les listes tolèrent une perte de focus pendant la pression.
    deplacerFocusSafari(screen.getByRole('button', { name: 'autre' }));
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });
});

describe('DateInput — synchronisation dans le rendu (préremplissage puis frappe immédiate)', () => {
  // Lit le texte affiché dans un effet de mise en page : il s'exécute dans le même commit que le
  // changement de valeur, avant que le navigateur ne puisse traiter une frappe.
  function Sonde({ value, onLu }: { value: string; onLu: (texte: string) => void }) {
    useLayoutEffect(() => {
      onLu((screen.getByLabelText('date') as HTMLInputElement).value);
    }, [value, onLu]);
    return null;
  }

  function SondeHarness({ value, onLu }: { value: string; onLu: (texte: string) => void }) {
    return (
      <>
        <DateInput aria-label="date" value={value} onChange={() => {}} />
        <Sonde value={value} onLu={onLu} />
      </>
    );
  }

  it('DateInput_valeurChangeeDeLExterieur_texteAJourDansLeMemeCommit', () => {
    const onLu = vi.fn();
    const { rerender } = render(<SondeHarness value="" onLu={onLu} />);

    rerender(<SondeHarness value="2026-12-17" onLu={onLu} />);

    expect(onLu.mock.calls).toEqual([[''], ['17/12/2026']]);
  });

  it('DateInput_videeDeLExterieur_texteVideDansLeMemeCommit', () => {
    const onLu = vi.fn();
    const { rerender } = render(<SondeHarness value="2024-03-15" onLu={onLu} />);

    rerender(<SondeHarness value="" onLu={onLu} />);

    expect(onLu.mock.calls).toEqual([['15/03/2024'], ['']]);
  });

  it('DateInput_saisieApresPreremplissage_remplaceLePreremplissage', async () => {
    // Comme une modale qui préremplit la date du jour dans un effet à l'ouverture.
    function PrefillHarness() {
      const [v, setV] = useState('');
      useEffect(() => setV('2026-12-17'), []);
      return (
        <>
          <DateInput aria-label="date" value={v} onChange={setV} />
          <output data-testid="value">{v}</output>
        </>
      );
    }
    render(<PrefillHarness />);
    const input = screen.getByLabelText('date');
    expect(input).toHaveValue('17/12/2026');

    await userEvent.clear(input);
    await userEvent.type(input, '17102026');
    fireEvent.blur(input);

    expect(input).toHaveValue('17/10/2026');
    expect(screen.getByTestId('value')).toHaveTextContent('2026-10-17');
  });

  it('DateInput_valeurHeriteeRecueApresMontage_afficheeEtRemonteeEnIso', () => {
    const onChange = vi.fn();
    const { rerender } = render(<DateInput aria-label="date" value="" onChange={onChange} />);

    rerender(<DateInput aria-label="date" value="2016/11/02" onChange={onChange} />);

    expect(screen.getByLabelText('date')).toHaveValue('02/11/2016');
    expect(onChange).toHaveBeenCalledTimes(1);
    expect(onChange).toHaveBeenCalledWith('2016-11-02');
  });
});
