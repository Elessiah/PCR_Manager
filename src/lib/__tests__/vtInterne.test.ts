import { describe, it, expect } from 'vitest';
import { derniereGrille, nomFichierVtPdf, suggestionsUniques, vtItemLibelle } from '../vtInterne';
import type { VtInterneGrille } from '../../types/domain';

const g = (verification_id: number, appareil_id: number, date_realisation: string) => ({ verification_id, appareil_id, date_realisation }) as VtInterneGrille;

describe('vtInterne', () => {
  it('vtItemLibelle_unknownCode_returnsCode', () => {
    expect(vtItemLibelle('inconnu')).toBe('inconnu');
  });

  it('derniereGrille_otherAppareilIgnored_latestDateThenId', () => {
    const grilles = [g(1, 1, '2025-03-01'), g(4, 1, '2025-03-01'), g(9, 2, '2026-01-01'), g(2, 1, '2024-12-01')];
    expect(derniereGrille(grilles, 1)?.verification_id).toBe(4);
  });

  it('suggestionsUniques_caseAndSpacesIgnored_alphabeticalFirstSpellingKept', () => {
    expect(suggestionsUniques(['  b', 'A', 'a ', '', null, 'b  c', 'B C'])).toEqual(['A', 'b', 'b c']);
  });

  it('nomFichierVtPdf_accentsAndUnsafeChars_sanitised', () => {
    expect(nomFichierVtPdf('Salle 1 / Arceau é', '2025-03-10')).toBe('VT_interne_Salle_1_Arceau_e_2025-03-10.pdf');
  });

  it('nomFichierVtPdf_onlyUnsafeChars_fallbackAppareil', () => {
    expect(nomFichierVtPdf('/// ...', '2025-03-10T08:00:00')).toBe('VT_interne_appareil_2025-03-10.pdf');
  });
});
