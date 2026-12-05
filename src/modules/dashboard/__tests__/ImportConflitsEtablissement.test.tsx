import { describe, it, expect, vi } from 'vitest';
import userEvent from '@testing-library/user-event';
import { render, screen } from '@testing-library/react';
import {
  ImportConflitsEtablissement,
  choixEtablissement,
  choixMaintenances,
  clesLiees,
} from '../ImportConflitsEtablissement';
import type { ChampConflitEtablissement, ConflitDelai, ConflitEtablissement, ConflitEvaluation, ConflitFormation, ConflitMaintenance } from '../../../types/domain';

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
    expect(onConfirm).toHaveBeenCalledWith([expect.objectContaining({ etablissementId: 1, champsImportes: [] })], expect.anything(), expect.anything(), expect.anything(), expect.anything());
  });

  it('confirmer_valeurImporteeChoisie_envoieLeChamp', async () => {
    const { onConfirm, user } = renderStep();
    await user.click(screen.getByLabelText(/^Dénomination : prendre la valeur importée/));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([expect.objectContaining({ etablissementId: 1, champsImportes: ['denomination'] })], expect.anything(), expect.anything(), expect.anything(), expect.anything());
  });

  it('choix_champDeGroupe_basculeToutLeGroupe', async () => {
    const { onConfirm, user } = renderStep();
    await user.click(screen.getByLabelText(/^Numéro d'enregistrement : prendre la valeur importée/));
    expect(screen.getByLabelText(/^Date d'échéance du numéro d'enregistrement : prendre la valeur importée/)).toBeChecked();
    await user.click(screen.getByLabelText(/^Date d'échéance du numéro d'enregistrement : garder la valeur actuelle/));
    expect(screen.getByLabelText(/^Numéro d'enregistrement : garder la valeur actuelle/)).toBeChecked();
    await user.click(screen.getByLabelText(/^Numéro d'enregistrement : prendre la valeur importée/));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([expect.objectContaining({ etablissementId: 1, champsImportes: ['numero_enregistrement', 'enregistrement_date_echeance'] })], expect.anything(), expect.anything(), expect.anything(), expect.anything());
  });

  it('toutImporter_tousLesChamps', async () => {
    const { onConfirm, user } = renderStep();
    await user.click(screen.getByRole('button', { name: 'Tout importer' }));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([expect.objectContaining({
      etablissementId: 1,
      champsImportes: ['denomination', 'numero_enregistrement', 'enregistrement_date_echeance', 'irsn_date_echeance'],
    })], expect.anything(), expect.anything(), expect.anything(), expect.anything());
  });

  it('toutGarder_apresToutImporter_aucunChamp', async () => {
    const { onConfirm, user } = renderStep();
    await user.click(screen.getByRole('button', { name: 'Tout importer' }));
    await user.click(screen.getByRole('button', { name: 'Tout garder' }));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([expect.objectContaining({ etablissementId: 1, champsImportes: [] })], expect.anything(), expect.anything(), expect.anything(), expect.anything());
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
    expect(onConfirm).toHaveBeenCalledWith([expect.objectContaining({ champsImportes: ['denomination'] })], expect.anything(), expect.anything(), expect.anything(), expect.anything());
  });

  it('affichage_erreur_messageVisible', () => {
    renderStep({ error: 'Import interrompu : choix incohérent' });
    expect(screen.getByText('Import interrompu : choix incohérent')).toBeInTheDocument();
  });
});

describe('ImportConflitsEtablissement — délais et évaluations (revue données cycle 1)', () => {
  const conflitsDelais: ConflitDelai[] = [
    { cle: 'config:visite_medicale', libelle: 'Visite médicale', valeur_actuelle: 2, valeur_importee: null },
  ];
  const conflitsEvaluations: ConflitEvaluation[] = [{
    cle: 'evaluation:1:2026-03-01',
    travailleur: 'Jean Dupont',
    date_evaluation: '2026-03-01',
    resume_actuel: 'Habilité au poste',
    resume_importe: 'Non habilité au poste : 1 item à acquérir',
    empreinte_actuelle: 'T|a=A',
    empreinte_importee: 'T|a=E',
  }];
  const renderSimple = () => renderStep({ conflits: [], conflitsDelais, conflitsEvaluations });
  const evaluationsVues = [{ cle: 'evaluation:1:2026-03-01', empreinteActuelle: 'T|a=A', empreinteImportee: 'T|a=E' }];
  const delaisVus = [{ cle: 'config:visite_medicale', valeurActuelle: 2, valeurImportee: null }];

  it('affichage_seulementDelaisEtEvaluations_titreGeneriqueEtLignes', () => {
    renderSimple();
    expect(screen.getByRole('heading', { name: 'Valeurs différentes' })).toHaveFocus();
    expect(screen.getByLabelText("Délai d'alerte par défaut : Visite médicale : garder la valeur actuelle, 2 mois")).toBeChecked();
    expect(screen.getByLabelText("Délai d'alerte par défaut : Visite médicale : prendre la valeur importée, délai par défaut")).not.toBeChecked();
    expect(screen.getByLabelText('Jean Dupont — 01/03/2026 : prendre la valeur importée, Non habilité au poste : 1 item à acquérir')).toBeInTheDocument();
  });

  it('confirmer_parDefaut_aucuneValeurImporteeMaisDifferencesVuesEnvoyees', async () => {
    const { onConfirm, user } = renderSimple();
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith(
      [],
      { delaisImportes: [], delaisVus },
      { evaluationsImportees: [], evaluationsVues },
      { formationsImportees: [], formationsVues: [] },
      { maintenancesImportees: [], maintenancesVues: [] },
    );
  });

  it('confirmer_evaluationImportee_envoieSaCle', async () => {
    const { onConfirm, user } = renderSimple();
    await user.click(screen.getByLabelText(/^Jean Dupont — 01\/03\/2026 : prendre la valeur importée/));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith(
      [],
      { delaisImportes: [], delaisVus },
      { evaluationsImportees: ['evaluation:1:2026-03-01'], evaluationsVues },
      { formationsImportees: [], formationsVues: [] },
      { maintenancesImportees: [], maintenancesVues: [] },
    );
  });

  it('confirmer_delaiImporte_envoieSaCle', async () => {
    const { onConfirm, user } = renderSimple();
    await user.click(screen.getByLabelText(/^Délai d'alerte par défaut : Visite médicale : prendre la valeur importée/));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith(
      [],
      { delaisImportes: ['config:visite_medicale'], delaisVus },
      { evaluationsImportees: [], evaluationsVues },
      { formationsImportees: [], formationsVues: [] },
      { maintenancesImportees: [], maintenancesVues: [] },
    );
  });

  it('toutImporter_inclutDelaisEtEvaluations', async () => {
    const { onConfirm, user } = renderSimple();
    await user.click(screen.getByRole('button', { name: 'Tout importer' }));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith(
      [],
      { delaisImportes: ['config:visite_medicale'], delaisVus },
      { evaluationsImportees: ['evaluation:1:2026-03-01'], evaluationsVues },
      { formationsImportees: [], formationsVues: [] },
      { maintenancesImportees: [], maintenancesVues: [] },
    );
  });

  it('toutGarder_apresToutImporter_aucuneCle', async () => {
    const { onConfirm, user } = renderSimple();
    await user.click(screen.getByRole('button', { name: 'Tout importer' }));
    await user.click(screen.getByRole('button', { name: 'Tout garder' }));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith(
      [],
      { delaisImportes: [], delaisVus },
      { evaluationsImportees: [], evaluationsVues },
      { formationsImportees: [], formationsVues: [] },
      { maintenancesImportees: [], maintenancesVues: [] },
    );
  });
});

describe('ImportConflitsEtablissement — formations aux appareils (lot G)', () => {
  const conflitsFormations: ConflitFormation[] = [{
    cle: 'formation:1:2', travailleur: 'Jean Dupont', appareil: 'Arceau bloc',
    date_actuelle: '2026-01-15', date_importee: '2025-11-02',
  }];
  const formationsVues = [{ cle: 'formation:1:2', dateActuelle: '2026-01-15', dateImportee: '2025-11-02' }];
  const renderFormations = () => renderStep({ conflits: [], conflitsFormations });

  it('affichage_formation_datesJJMMAAAA_gardeLaDateDuPosteParDefaut', () => {
    renderFormations();
    expect(screen.getByText('Formations aux appareils')).toBeInTheDocument();
    expect(screen.getByLabelText('Jean Dupont — Arceau bloc : garder la valeur actuelle, Formé le 15/01/2026')).toBeChecked();
    expect(screen.getByLabelText('Jean Dupont — Arceau bloc : prendre la valeur importée, Formé le 02/11/2025')).not.toBeChecked();
  });

  it('confirmer_parDefaut_aucuneFormationImporteeMaisDifferencesVues', async () => {
    const { onConfirm, user } = renderFormations();
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([], expect.anything(), expect.anything(), { formationsImportees: [], formationsVues }, expect.anything());
  });

  it('confirmer_formationImportee_envoieSaCle', async () => {
    const { onConfirm, user } = renderFormations();
    await user.click(screen.getByLabelText(/^Jean Dupont — Arceau bloc : prendre la valeur importée/));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([], expect.anything(), expect.anything(), { formationsImportees: ['formation:1:2'], formationsVues }, expect.anything());
  });

  it('toutImporter_inclutLesFormations', async () => {
    const { onConfirm, user } = renderFormations();
    await user.click(screen.getByRole('button', { name: 'Tout importer' }));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([], expect.anything(), expect.anything(), { formationsImportees: ['formation:1:2'], formationsVues }, expect.anything());
  });
});

describe('ImportConflitsEtablissement — maintenances et VT internes (lot H)', () => {
  const conflitsMaintenances: ConflitMaintenance[] = [{
    cle: 'panne:3:2026-02-10:defaut du generateur', appareil: 'Arceau bloc', libelle: 'Panne du 10/02/2026',
    actuel: 'Défaut du générateur : arrêt', importe: 'Défaut du générateur : redémarré',
  }];
  const maintenancesVues = [{ cle: 'panne:3:2026-02-10:defaut du generateur', actuel: 'Défaut du générateur : arrêt', importe: 'Défaut du générateur : redémarré' }];
  const renderMaintenances = () => renderStep({ conflits: [], conflitsMaintenances });

  it('affichage_maintenance_libelleAppareilEtValeurActuelleParDefaut', () => {
    renderMaintenances();
    expect(screen.getByText('Maintenances et vérifications techniques internes')).toBeInTheDocument();
    expect(screen.getByLabelText('Arceau bloc — Panne du 10/02/2026 : garder la valeur actuelle, Défaut du générateur : arrêt')).toBeChecked();
    expect(screen.getByLabelText('Arceau bloc — Panne du 10/02/2026 : prendre la valeur importée, Défaut du générateur : redémarré')).not.toBeChecked();
  });

  it('confirmer_parDefaut_aucuneMaintenanceImporteeMaisDifferencesVues', async () => {
    const { onConfirm, user } = renderMaintenances();
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([], expect.anything(), expect.anything(), expect.anything(), { maintenancesImportees: [], maintenancesVues });
  });

  it('toutImporter_inclutLesMaintenances', async () => {
    const { onConfirm, user } = renderMaintenances();
    await user.click(screen.getByRole('button', { name: 'Tout importer' }));
    await user.click(screen.getByRole('button', { name: "Confirmer l'import" }));
    expect(onConfirm).toHaveBeenCalledWith([], expect.anything(), expect.anything(), expect.anything(), {
      maintenancesImportees: ['panne:3:2026-02-10:defaut du generateur'], maintenancesVues,
    });
  });
});

describe('choixMaintenances', () => {
  it('neRetientQueLesClesChoisies_etEnvoieToutesLesDifferencesVues', () => {
    const c = (cle: string): ConflitMaintenance => ({ cle, appareil: 'A', libelle: 'L', actuel: 'x', importe: 'y' });
    expect(choixMaintenances([c('a'), c('b')], new Set(['b', 'inconnue']))).toEqual({
      maintenancesImportees: ['b'],
      maintenancesVues: [{ cle: 'a', actuel: 'x', importe: 'y' }, { cle: 'b', actuel: 'x', importe: 'y' }],
    });
  });
});
