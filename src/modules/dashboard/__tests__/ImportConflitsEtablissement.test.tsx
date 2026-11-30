import { describe, it, expect, vi } from 'vitest';
import userEvent from '@testing-library/user-event';
import { render, screen } from '@testing-library/react';
import {
  ImportConflitsEtablissement,
  choixEtablissement,
  erreurValeurImportee,
} from '../ImportConflitsEtablissement';
import type { ChampConflitEtablissement, ConflitEtablissement } from '../../../types/domain';

const champ = (c: Partial<ChampConflitEtablissement> & { champ: string }): ChampConflitEtablissement => ({
  libelle: c.champ,
  est_date: false,
  valeur_actuelle: 'actuelle',
  valeur_importee: 'importee',
  ...c,
});

const conflits: ConflitEtablissement[] = [{
  etablissement_id: 1,
  denomination: 'Clinique Locale',
  champs: [
    champ({ champ: 'denomination', libelle: 'Dénomination', valeur_actuelle: 'Clinique Locale', valeur_importee: 'Clinique Importée' }),
    champ({ champ: 'code_postal', libelle: 'Code postal', valeur_actuelle: '69003', valeur_importee: '6900' }),
    champ({ champ: 'irsn_date_echeance', libelle: "Date d'échéance de l'inventaire IRSN", est_date: true, valeur_actuelle: null, valeur_importee: '2027-01-15' }),
  ],
}];

function renderStep(props: Partial<React.ComponentProps<typeof ImportConflitsEtablissement>> = {}) {
  const onConfirm = vi.fn();
  const onCancel = vi.fn();
  render(<ImportConflitsEtablissement conflits={conflits} loading={false} error="" onConfirm={onConfirm} onCancel={onCancel} {...props} />);
  return { onConfirm, onCancel, user: userEvent.setup() };
}

describe('erreurValeurImportee', () => {
  it('erreurValeurImportee_codePostalInvalide_message', () => {
    expect(erreurValeurImportee(champ({ champ: 'code_postal', valeur_importee: '6900' }))).toMatch(/.+/);
  });

  it('erreurValeurImportee_codePostalValide_null', () => {
    expect(erreurValeurImportee(champ({ champ: 'code_postal', valeur_importee: '69003' }))).toBeNull();
  });

  it('erreurValeurImportee_champNonControle_null', () => {
    expect(erreurValeurImportee(champ({ champ: 'ville', valeur_importee: '' }))).toBeNull();
  });
});

describe('choixEtablissement', () => {
  it('choixEtablissement_cleSelectionnee_seulsCesChamps', () => {
    expect(choixEtablissement(conflits, new Set(['1:denomination']))).toEqual([
      { etablissementId: 1, champsImportes: ['denomination'] },
    ]);
  });
});

describe('ImportConflitsEtablissement', () => {
  it('confirmer_parDefaut_gardeToutesLesValeursActuelles', async () => {
    const { onConfirm, user } = renderStep();
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([{ etablissementId: 1, champsImportes: [] }]);
  });

  it('confirmer_valeurImporteeChoisie_envoieLeChamp', async () => {
    const { onConfirm, user } = renderStep();
    await user.click(screen.getByLabelText('Dénomination : prendre la valeur importée'));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([{ etablissementId: 1, champsImportes: ['denomination'] }]);
  });

  it('toutImporter_valeurInvalide_ignoreeEtRadioDesactive', async () => {
    const { onConfirm, user } = renderStep();
    expect(screen.getByLabelText('Code postal : prendre la valeur importée')).toBeDisabled();
    expect(screen.getByText(/Valeur importée invalide, non proposée/)).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Tout importer' }));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([{ etablissementId: 1, champsImportes: ['denomination', 'irsn_date_echeance'] }]);
  });

  it('toutGarder_apresToutImporter_aucunChamp', async () => {
    const { onConfirm, user } = renderStep();
    await user.click(screen.getByRole('button', { name: 'Tout importer' }));
    await user.click(screen.getByRole('button', { name: 'Tout garder' }));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([{ etablissementId: 1, champsImportes: [] }]);
  });

  it('annuler_appelleOnCancelSansConfirmer', async () => {
    const { onConfirm, onCancel, user } = renderStep();
    await user.click(screen.getByRole('button', { name: "Annuler l'import" }));
    expect(onCancel).toHaveBeenCalled();
    expect(onConfirm).not.toHaveBeenCalled();
  });

  it('affichage_dateEtValeurVide_formatFrancais', () => {
    renderStep();
    expect(screen.getByText('15/01/2027')).toBeInTheDocument();
    expect(screen.getByText('(vide)')).toBeInTheDocument();
  });

  it('affichage_erreur_messageVisible', () => {
    renderStep({ error: 'Import interrompu : choix incohérent' });
    expect(screen.getByText('Import interrompu : choix incohérent')).toBeInTheDocument();
  });
});
