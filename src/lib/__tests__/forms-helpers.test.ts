import { describe, it, expect } from 'vitest';
import { parseFrDate, maskFrDate, isoToFr, formatDateFr, validateDate, isValidIsoDate, addMonthsIso, birthDateRules } from '../dates';
import { mod97, validateNss, normalizeNss, formatNss, validateSiret, normalizePhone, validatePhone, validateEmail, validateAdeliRpps } from '../formats';
import { getErrorMessage } from '../errors';

describe('dates', () => {
  it('parse les formats français courants en ISO', () => {
    expect(parseFrDate('15/03/1985')).toBe('1985-03-15');
    expect(parseFrDate('15-03-1985')).toBe('1985-03-15');
    expect(parseFrDate('15.03.1985')).toBe('1985-03-15');
    expect(parseFrDate('1/3/1985')).toBe('1985-03-01');
    expect(parseFrDate('15031985')).toBe('1985-03-15');
    expect(parseFrDate('15/03/85')).toBe('1985-03-15');
    expect(parseFrDate('1985-03-15')).toBe('1985-03-15');
  });

  it('ne confond jamais jour et mois', () => {
    expect(parseFrDate('03/04/2020')).toBe('2020-04-03');
    expect(parseFrDate('13/01/2020')).toBe('2020-01-13');
    expect(parseFrDate('01/13/2020')).toBeNull(); // format US refusé
  });

  it('refuse les dates inexistantes ou incomplètes', () => {
    expect(parseFrDate('31/02/2020')).toBeNull();
    expect(parseFrDate('29/02/2023')).toBeNull();
    expect(parseFrDate('29/02/2024')).toBe('2024-02-29');
    expect(parseFrDate('15/03')).toBeNull();
    expect(parseFrDate('')).toBeNull();
  });

  it('masque la saisie avec des « / »', () => {
    expect(maskFrDate('15')).toBe('15');
    expect(maskFrDate('150')).toBe('15/0');
    expect(maskFrDate('1503')).toBe('15/03');
    expect(maskFrDate('15031985')).toBe('15/03/1985');
    expect(maskFrDate('15/')).toBe('15/');
    expect(maskFrDate('15/03/1985')).toBe('15/03/1985');
    expect(maskFrDate('1/3/85')).toBe('1/3/85');
  });

  it('formate pour affichage sans décalage de fuseau', () => {
    expect(isoToFr('1985-03-15')).toBe('15/03/1985');
    expect(isoToFr('2024-01-01T00:00:00Z')).toBe('01/01/2024');
    expect(formatDateFr(null)).toBe('—');
    expect(formatDateFr(undefined, '')).toBe('');
  });

  it('valide avec des messages explicites', () => {
    expect(validateDate('', { required: true, label: 'La date' })).toMatch(/obligatoire/);
    expect(validateDate('15/03', { label: 'La date' })).toMatch(/incomplète.*JJ\/MM\/AAAA/);
    expect(validateDate('03/25/1985', { label: 'La date' })).toMatch(/inversés — saisissez 25\/03\/1985/);
    expect(validateDate('31/04/2024', { label: 'La date' })).toMatch(/n'existe pas/);
    expect(validateDate('2199-01-01', { notFuture: true })).toMatch(/futur/);
    expect(validateDate('2024-01-01', { min: '2024-06-01' })).toMatch(/01\/06\/2024/);
    expect(validateDate('2024-01-01')).toBeNull();
    expect(isValidIsoDate('2024-02-30')).toBe(false);
  });

  it('détecte une date de naissance implausible', () => {
    expect(validateDate(addMonthsIso(new Date().toISOString().slice(0, 10), -12), birthDateRules())).toMatch(/moins de 14 ans/);
    expect(validateDate('1900-01-01', birthDateRules())).toMatch(/trop ancienne/);
    expect(validateDate('1985-03-15', birthDateRules())).toBeNull();
  });

  it('ajoute des mois en gérant les fins de mois', () => {
    expect(addMonthsIso('2024-01-31', 1)).toBe('2024-02-29');
    expect(addMonthsIso('2024-03-15', 12)).toBe('2025-03-15');
  });
});

describe('mod97 (sans BigInt)', () => {
  it('donne le même reste que BigInt, y compris sur 13 chiffres et Corse convertie', () => {
    for (const n of ['0', '96', '97', '98', '1850375123456', '2851919123456', '9999999999999', '1000000000000', '0000000000001']) {
      expect(mod97(n)).toBe(Number(BigInt(n) % 97n));
    }
  });
});

describe('formats', () => {
  // NIR fictif avec clé valide : 1 85 03 75 123 456 + clé
  const body = '1850375123456';
  const key = String(97 - Number(BigInt(body) % 97n)).padStart(2, '0');
  const nir = body + key;

  it('NSS : accepte espaces et valide la clé', () => {
    expect(validateNss(formatNss(nir))).toBeNull();
    expect(normalizeNss('1 85 03 75 123 456 ' + key)).toBe(nir);
    expect(validateNss(body + '00')).toMatch(/clé/);
    expect(validateNss('12345')).toMatch(/15 chiffres/);
    expect(validateNss('1850375A23456' + key)).toMatch(/chiffres/);
  });

  it('SIRET : longueur et clé de Luhn', () => {
    expect(validateSiret('732 829 320 00074')).toBeNull();
    expect(validateSiret('73282932000075')).toMatch(/clé/);
    expect(validateSiret('123')).toMatch(/14 chiffres/);
  });

  it('téléphone : normalise au format français', () => {
    expect(normalizePhone('0612345678')).toBe('06 12 34 56 78');
    expect(normalizePhone('+33 6 12 34 56 78')).toBe('06 12 34 56 78');
    expect(validatePhone('06.12.34.56.78')).toBeNull();
    expect(validatePhone('0612')).toMatch(/10 chiffres/);
  });

  it('validatePhone_30caracteres_accepte', () => {
    expect(validatePhone('+1 202 555 0100' + ' '.repeat(14) + '9')).toBeNull();
  });

  it('validatePhone_31caracteres_tropLong', () => {
    expect(validatePhone('+1 202 555 0100' + ' '.repeat(15) + '9')).toMatch(/trop long/);
  });

  it('email et ADELI/RPPS', () => {
    expect(validateEmail('jean.dupont@clinique.fr')).toBeNull();
    expect(validateEmail('jean.dupont')).toMatch(/@/);
    expect(validateEmail('jean@clinique')).toMatch(/domaine/);
    expect(validateAdeliRpps('10001234567')).toBeNull();
    expect(validateAdeliRpps('123')).toMatch(/9 chiffres/);
  });
});

describe('getErrorMessage', () => {
  it('lit les rejets Tauri sous forme de chaîne', () => {
    expect(getErrorMessage('Délai invalide')).toBe('Délai invalide');
    expect(getErrorMessage(new Error('boom'))).toBe('boom');
  });

  it('traduit les erreurs SQLite', () => {
    expect(getErrorMessage('UNIQUE constraint failed: appareil.numero_serie')).toMatch(/numéro de série doit être unique/);
    expect(getErrorMessage('FOREIGN KEY constraint failed')).toMatch(/lié à d'autres données/);
    expect(getErrorMessage('NOT NULL constraint failed: travailleur.nom')).toBe('Le nom est obligatoire.');
    expect(getErrorMessage('CHECK constraint failed: fonction IN (...)')).toMatch(/fonction/);
  });

  it('traduit les messages backend connus et ajoute le contexte', () => {
    expect(getErrorMessage('SIRET invalide')).toMatch(/14 chiffres/);
    expect(getErrorMessage('Date invalide', 'Impossible d\'enregistrer')).toMatch(/^Impossible d'enregistrer : une date/);
    expect(getErrorMessage(undefined, 'Échec de la suppression')).toBe('Échec de la suppression. Réessayez.');
  });
});
