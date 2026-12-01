import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import CompetenceCard, { competenceStatusDetail } from '../CompetenceCard';

// Aujourd'hui : 15/05/2026.
describe('competenceStatusDetail', () => {
  beforeEach(() => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    vi.setSystemTime(new Date('2026-05-15T12:00:00'));
  });
  afterEach(() => { vi.useRealTimers(); });

  it('competenceStatusDetail_aucuneValidation_retourneNonValidee', () => {
    expect(competenceStatusDetail(undefined, 3)).toBe('Non validée');
  });

  it('competenceStatusDetail_invalideeALaMain_retourneNonValidee', () => {
    expect(competenceStatusDetail({ validated: 0, date_validation: null, date_peremption: null }, 3)).toBe('Non validée');
  });

  it('competenceStatusDetail_valideAvecPeremption_afficheLesDeuxDates', () => {
    const detail = competenceStatusDetail({ validated: 1, date_validation: '2025-03-12', date_peremption: '2028-03-12' }, 3);
    expect(detail).toBe("Valide · validée le 12/03/2025 · jusqu'au 12/03/2028");
  });

  it('competenceStatusDetail_validePermanente_afficheSansPeremption', () => {
    const detail = competenceStatusDetail({ validated: 1, date_validation: '2025-03-12', date_peremption: null }, 3);
    expect(detail).toBe('Valide · validée le 12/03/2025 · sans péremption');
  });

  it('competenceStatusDetail_dansLeDelaiAlerte_afficheARenouveler', () => {
    const detail = competenceStatusDetail({ validated: 1, date_validation: '2023-06-01', date_peremption: '2026-06-01' }, 3);
    expect(detail).toBe("À renouveler · validée le 01/06/2023 · jusqu'au 01/06/2026");
  });

  it('competenceStatusDetail_desactiveeAPeremption_afficheExpireeLe', () => {
    const detail = competenceStatusDetail({ validated: 0, date_validation: '2023-01-10', date_peremption: '2026-01-10' }, 3);
    expect(detail).toBe('Expirée le 10/01/2026');
  });
});

describe('CompetenceCard', () => {
  it('CompetenceCard_rendu_afficheNumeroLibelleEtStatut', () => {
    render(
      <CompetenceCard
        numero={3}
        libelle="Mise sous tension"
        alertMonths={3}
        competence={{ validated: 1, date_validation: '2025-03-12', date_peremption: null }}
        onClick={() => {}}
      />,
    );
    expect(screen.getByText('03')).toBeInTheDocument();
    expect(screen.getByText('Mise sous tension')).toBeInTheDocument();
    expect(screen.getByText('Valide · validée le 12/03/2025 · sans péremption')).toBeInTheDocument();
  });

  it('CompetenceCard_desactivee_neDeclenchePasOnClick', async () => {
    const onClick = vi.fn();
    render(<CompetenceCard libelle="Mise sous tension" alertMonths={3} competence={undefined} disabled onClick={onClick} />);
    const bouton = screen.getByRole('button', { name: /Mise sous tension/ });
    expect(bouton).toBeDisabled();
    await userEvent.click(bouton);
    expect(onClick).not.toHaveBeenCalled();
  });

  it('CompetenceCard_clic_appelleOnClick', async () => {
    const onClick = vi.fn();
    render(<CompetenceCard libelle="Mise sous tension" alertMonths={3} competence={undefined} onClick={onClick} />);
    await userEvent.click(screen.getByRole('button', { name: /Mise sous tension/ }));
    expect(onClick).toHaveBeenCalledTimes(1);
  });
});
