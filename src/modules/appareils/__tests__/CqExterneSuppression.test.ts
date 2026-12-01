import { describe, it, expect } from 'vitest';
import { consequencesSuppression } from '../CqExterneSuppression';

const interne = (id: number, statut: string, date_realisation: string | null = null) => ({ id, statut, date_echeance: '2026-04-15', date_realisation });

describe('consequencesSuppression', () => {
  it('un non réalisé, deux réalisés (dont un daté sans le statut), sans nouvelle référence', () => {
    expect(consequencesSuppression([
      interne(1, 'planifie'),
      interne(2, 'realise', '2026-04-10'),
      interne(3, 'planifie', '2026-07-01'),
    ])).toEqual([
      'Son contrôle interne non réalisé sera supprimé.',
      "Ses 2 contrôles internes réalisés seront conservés dans l'historique (« Contrôles détachés »).",
      'Cette action est irréversible.',
    ]);
  });

  it('non réalisé mais renseigné : annoncé conservé, pas supprimé', () => {
    expect(consequencesSuppression([
      { ...interne(1, 'planifie'), realise_par: 'Dr X' },
      interne(2, 'planifie'),
    ])).toEqual([
      'Son contrôle interne non réalisé sera supprimé.',
      "Son contrôle interne non réalisé mais renseigné (réalisé par, organisme ou observations) sera conservé dans l'historique (« Contrôles détachés »).",
      'Cette action est irréversible.',
    ]);
  });

  it('plusieurs non réalisés renseignés : phrase au pluriel, aucun supprimé', () => {
    expect(consequencesSuppression([
      { ...interne(1, 'planifie'), observations: 'Conforme' },
      { ...interne(2, 'en_retard'), organisme: 'Labo' },
    ])).toEqual([
      "Ses 2 contrôles internes non réalisés mais renseignés (réalisé par, organisme ou observations) seront conservés dans l'historique (« Contrôles détachés »).",
      'Cette action est irréversible.',
    ]);
  });

  it('« En retard » compte comme non réalisé ; référence suivante annoncée', () => {
    expect(consequencesSuppression([interne(1, 'en_retard'), interne(2, 'planifie')], '2025-01-10')).toEqual([
      'Ses 2 contrôles internes non réalisés seront supprimés.',
      'Le contrôle externe du 10/01/2025 redevient la référence du cycle : ses contrôles internes non réalisés compteront à nouveau dans les alertes.',
      'Cette action est irréversible.',
    ]);
  });
});
