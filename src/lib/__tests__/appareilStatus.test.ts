import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';
import { appareilGlobalStatus } from '../appareilStatus';

const v = (type_: string, date_realisation: string) => ({ type_, date_realisation });
let nextId = 100;
/** Les internes sont rattachés par défaut au CQ externe `externe` (id 1). */
const c = (type_: string, date_echeance: string, statut = 'planifie', controle_externe_id: number | null = type_ === 'externe' ? null : 1) =>
  ({ id: type_ === 'externe' ? 1 : nextId++, type_, date_echeance, statut, controle_externe_id });

const annuelleOk = v('annuelle_interne', '2026-10-01');
const triennaleOk = v('triennale_externe', '2025-06-01');
const externe = c('externe', '2027-10-01', 'realise');

describe('appareilGlobalStatus (règles de la fiche appareil)', () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.setSystemTime(new Date('2026-11-30T10:00:00'));
  });
  afterEach(() => { vi.useRealTimers(); });

  it('externe de référence non réalisé et échu : « en_retard » (comme les compteurs)', () => {
    expect(appareilGlobalStatus([annuelleOk, triennaleOk], [c('externe', '2025-06-01', 'planifie')])).toBe('en_retard');
  });

  it('externe de référence non réalisé, échéance dans moins de 3 mois : « a_prevoir »', () => {
    expect(appareilGlobalStatus([annuelleOk, triennaleOk], [c('externe', '2027-01-15', 'planifie')])).toBe('a_prevoir');
  });

  it('externe réalisé à échéance passée : ne compte pas', () => {
    expect(appareilGlobalStatus([annuelleOk, triennaleOk], [c('externe', '2025-06-01', 'realise')])).toBe('valide');
  });

  it('appareilGlobalStatus_cqEcheanceHeriteePassee_enRetard', () => {
    expect(appareilGlobalStatus([annuelleOk, triennaleOk], [externe, c('partiel_interne', '02/11/2025')])).toBe('en_retard');
  });

  it('appareilGlobalStatus_verificationDateIllisible_neLEmportePasSurUneDateLisible', () => {
    expect(appareilGlobalStatus([v('annuelle_interne', 'inconnue'), annuelleOk, triennaleOk], [externe])).toBe('valide');
  });

  it('valide si tout est renseigné et à jour', () => {
    expect(appareilGlobalStatus([annuelleOk, triennaleOk], [externe])).toBe('valide');
  });

  it('en retard prime sur à prévoir (vérification annuelle échue + CQ à 89 jours)', () => {
    expect(
      appareilGlobalStatus([v('annuelle_interne', '2025-01-10')], [c('partiel_interne', '2027-02-27')]),
    ).toBe('en_retard');
  });

  it('à prévoir si un CQ interne non réalisé arrive dans les 3 mois', () => {
    expect(appareilGlobalStatus([annuelleOk, triennaleOk], [externe, c('complet_interne', '2027-01-15')])).toBe('a_prevoir');
  });

  it('ignore les CQ internes réalisés et prend la dernière vérification de chaque type', () => {
    expect(
      appareilGlobalStatus(
        [v('annuelle_interne', '2024-01-01'), annuelleOk, triennaleOk],
        [externe, c('partiel_interne', '2026-01-01', 'realise')],
      ),
    ).toBe('valide');
  });

  it('incomplet si une vérification ou le CQ externe n\'a jamais été saisi', () => {
    expect(appareilGlobalStatus([annuelleOk], [externe])).toBe('incomplet');
    expect(appareilGlobalStatus([annuelleOk, triennaleOk], [])).toBe('incomplet');
    expect(appareilGlobalStatus([], [])).toBe('incomplet');
  });

  describe('cycles de CQ : seul le cycle courant compte', () => {
    const ext = (id: number, date: string) => ({ id, type_: 'externe', date_echeance: date, date_realisation: date, statut: 'realise', controle_externe_id: null });
    const int = (id: number, type_: string, date: string, externeId: number | null, statut = 'planifie') =>
      ({ id, type_, date_echeance: date, statut, controle_externe_id: externeId });

    it("ignore un interne en retard d'un ancien cycle", () => {
      const controles = [
        ext(1, '2025-01-10'), int(2, 'partiel_interne', '2025-04-10', 1), // ancien cycle, jamais réalisé
        ext(5, '2026-10-01'), int(6, 'partiel_interne', '2027-04-01', 5),
      ];
      expect(appareilGlobalStatus([annuelleOk, triennaleOk], controles)).toBe('valide');
    });

    it('ignore un interne orphelin en retard', () => {
      expect(appareilGlobalStatus([annuelleOk, triennaleOk], [externe, int(9, 'complet_interne', '2025-01-01', null)])).toBe('valide');
    });

    it('les internes du cycle courant comptent toujours', () => {
      const controles = [ext(1, '2026-01-01'), ext(5, '2026-10-01'), int(6, 'partiel_interne', '2026-11-01', 5)];
      expect(appareilGlobalStatus([annuelleOk, triennaleOk], controles)).toBe('en_retard');
    });

    it("supprimer l'externe le plus récent : l'ancien cycle redevient courant", () => {
      const controles = [ext(1, '2025-01-10'), int(2, 'partiel_interne', '2025-04-10', 1)];
      expect(appareilGlobalStatus([annuelleOk, triennaleOk], controles)).toBe('en_retard');
    });

    it('seuls des internes orphelins : « incomplet » (aucun CQ externe)', () => {
      expect(appareilGlobalStatus([annuelleOk, triennaleOk], [int(2, 'partiel_interne', '2027-06-01', null, 'realise')])).toBe('incomplet');
    });
  });
});
