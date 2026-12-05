import { describe, it, expect, vi } from 'vitest';
import userEvent from '@testing-library/user-event';
import { render, screen } from '@testing-library/react';
import {
  ImportConflitsEtablissement,
  choixEtablissement,
  clesLiees,
} from '../ImportConflitsEtablissement';
import type { ChampConflitEtablissement, ConflitEtablissement } from '../../../types/domain';

const champ = (c: Partial<ChampConflitEtablissement> & { champ: string }): ChampConflitEtablissement => ({
  libelle: c.champ,
  est_date: false,
  groupe: null,
  valeur_actuelle: 'actuelle',
  valeur_importee: 'importee',
  ...c,
});

const conflits: ConflitEtablissement[] = [{
  etablissement_id: 1,
  denomination: 'Clinique Locale',
  champs: [
    champ({ champ: 'denomination', libelle: 'Dénomination', valeur_actuelle: 'Clinique Locale', valeur_importee: 'Clinique Importée' }),
    champ({ champ: 'numero_enregistrement', libelle: "Numéro d'enregistrement", groupe: 'enregistrement', valeur_actuelle: 'N-1', valeur_importee: 'N-2' }),
    champ({ champ: 'enregistrement_date_echeance', libelle: "Date d'échéance du numéro d'enregistrement", groupe: 'enregistrement', est_date: true, valeur_actuelle: '2027-01-01', valeur_importee: null }),
    champ({ champ: 'irsn_date_echeance', libelle: "Date d'échéance de l'inventaire IRSN", groupe: 'irsn', est_date: true, valeur_actuelle: null, valeur_importee: '2027-01-15' }),
  ],
}];

function renderStep(props: Partial<React.ComponentProps<typeof ImportConflitsEtablissement>> = {}) {
  const onConfirm = vi.fn();
  const onCancel = vi.fn();
  render(<ImportConflitsEtablissement conflits={conflits} loading={false} error="" onConfirm={onConfirm} onCancel={onCancel} {...props} />);
  return { onConfirm, onCancel, user: userEvent.setup() };
}

describe('clesLiees', () => {
  it('clesLiees_champDeGroupe_toutLeGroupe', () => {
    expect(clesLiees(conflits[0], conflits[0].champs[1])).toEqual(['1:numero_enregistrement', '1:enregistrement_date_echeance']);
  });

  it('clesLiees_champIndependant_luiSeul', () => {
    expect(clesLiees(conflits[0], conflits[0].champs[0])).toEqual(['1:denomination']);
  });
});

describe('choixEtablissement', () => {
  it('choixEtablissement_cleSelectionnee_seulsCesChamps', () => {
    expect(choixEtablissement(conflits, new Set(['1:denomination']))).toEqual([
      expect.objectContaining({ etablissementId: 1, champsImportes: ['denomination'] }),
    ]);
  });

  it('choixEtablissement_envoieLesDifferencesAffichees', () => {
    const [choix] = choixEtablissement(conflits, new Set());
    expect(choix.conflitsVus).toEqual(conflits[0].champs.map(ch => ({
      champ: ch.champ, valeurActuelle: ch.valeur_actuelle, valeurImportee: ch.valeur_importee,
    })));
  });
});

describe('ImportConflitsEtablissement', () => {
  it('confirmer_parDefaut_gardeToutesLesValeursActuelles', async () => {
    const { onConfirm, user } = renderStep();
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([expect.objectContaining({ etablissementId: 1, champsImportes: [] })], expect.anything(), expect.anything());
  });

  it('confirmer_valeurImporteeChoisie_envoieLeChamp', async () => {
    const { onConfirm, user } = renderStep();
    await user.click(screen.getByLabelText(/^Dénomination : prendre la valeur importée/));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([expect.objectContaining({ etablissementId: 1, champsImportes: ['denomination'] })], expect.anything(), expect.anything());
  });

  it('choix_champDeGroupe_basculeToutLeGroupe', async () => {
    const { onConfirm, user } = renderStep();
    await user.click(screen.getByLabelText(/^Numéro d'enregistrement : prendre la valeur importée/));
    expect(screen.getByLabelText(/^Date d'échéance du numéro d'enregistrement : prendre la valeur importée/)).toBeChecked();
    await user.click(screen.getByLabelText(/^Date d'échéance du numéro d'enregistrement : garder la valeur actuelle/));
    expect(screen.getByLabelText(/^Numéro d'enregistrement : garder la valeur actuelle/)).toBeChecked();
    await user.click(screen.getByLabelText(/^Numéro d'enregistrement : prendre la valeur importée/));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([expect.objectContaining({ etablissementId: 1, champsImportes: ['numero_enregistrement', 'enregistrement_date_echeance'] })], expect.anything(), expect.anything());
  });

  it('toutImporter_tousLesChamps', async () => {
    const { onConfirm, user } = renderStep();
    await user.click(screen.getByRole('button', { name: 'Tout importer' }));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([expect.objectContaining({
      etablissementId: 1,
      champsImportes: ['denomination', 'numero_enregistrement', 'enregistrement_date_echeance', 'irsn_date_echeance'],
    })], expect.anything(), expect.anything());
  });

  it('toutGarder_apresToutImporter_aucunChamp', async () => {
    const { onConfirm, user } = renderStep();
    await user.click(screen.getByRole('button', { name: 'Tout importer' }));
    await user.click(screen.getByRole('button', { name: 'Tout garder' }));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([expect.objectContaining({ etablissementId: 1, champsImportes: [] })], expect.anything(), expect.anything());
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
    expect(screen.getAllByText(/^\(vide\)/)).toHaveLength(2);
  });

  it('affichage_valeurImporteeVideSurValeurLocale_signaleLEffacement', () => {
    renderStep();
    expect(screen.getByText('(vide) : la valeur actuelle serait effacée')).toBeInTheDocument();
    expect(screen.getByLabelText(/^Date d'échéance du numéro d'enregistrement : prendre la valeur importée, \(vide\) : la valeur actuelle serait effacée/)).toBeInTheDocument();
    // Valeur locale vide : rien n'est effacé, pas d'avertissement.
    expect(screen.getByText('(vide)')).toBeInTheDocument();
  });

  it('accessibilite_nomDesChoix_contientLaValeurAffichee', () => {
    renderStep();
    expect(screen.getByLabelText('Dénomination : garder la valeur actuelle, Clinique Locale')).toBeChecked();
    expect(screen.getByLabelText('Dénomination : prendre la valeur importée, Clinique Importée')).not.toBeChecked();
    expect(screen.getByLabelText("Date d'échéance de l'inventaire IRSN : prendre la valeur importée, 15/01/2027")).toBeInTheDocument();
  });

  it('accessibilite_titreDeLEtape_recoitLeFocus', () => {
    renderStep();
    expect(screen.getByRole('heading', { name: 'Établissement : valeurs différentes' })).toHaveFocus();
  });

  it('clavier_flecheSurLesRadios_changeLeChoixDuChamp', async () => {
    const { onConfirm, user } = renderStep();
    await user.click(screen.getByLabelText(/^Dénomination : garder la valeur actuelle/));
    await user.keyboard('{ArrowDown}');
    expect(screen.getByLabelText(/^Dénomination : prendre la valeur importée/)).toBeChecked();
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([expect.objectContaining({ champsImportes: ['denomination'] })], expect.anything(), expect.anything());
  });

  it('affichage_erreur_messageVisible', () => {
    renderStep({ error: 'Import interrompu : choix incohérent' });
    expect(screen.getByText('Import interrompu : choix incohérent')).toBeInTheDocument();
  });
});
