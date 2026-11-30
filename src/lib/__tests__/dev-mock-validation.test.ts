import { describe, it, expect } from 'vitest';
import { devMockInvoke } from '../__mocks__/dev-data';
import type { Travailleur } from '../../types/domain';

// Le mock navigateur doit rejeter comme Tauri : avec une CHAÎNE, et les mêmes messages que le Rust.

function nirKey(body13: string): string {
  const b = body13.replace('2A', '19').replace('2B', '18');
  return String(97 - Number(BigInt(b) % 97n)).padStart(2, '0');
}

const base = { etablissementId: 1, nom: 'Dupont', prenom: 'Marie' };

describe('devMockInvoke — validations miroir du backend', () => {
  it('rejette un NSS à la clé incorrecte avec un message string', async () => {
    const err = await devMockInvoke('travailleur_create', { ...base, numeroSecuriteSociale: '185037512345600' })
      .catch((e: unknown) => e);
    expect(typeof err).toBe('string');
    expect(err).toContain('clé du n° de sécurité sociale');
  });

  it('stocke le NSS normalisé (sans espaces)', async () => {
    const body = '1850375123456';
    const id = await devMockInvoke<number>('travailleur_create', {
      ...base,
      numeroSecuriteSociale: `1 85 03 75 123 456 ${nirKey(body)}`,
    });
    const t = await devMockInvoke<Travailleur>('travailleur_get', { id });
    expect(t.numero_securite_sociale).toBe(`${body}${nirKey(body)}`);
  });

  it('rejette une date inexistante en nommant le champ', async () => {
    await expect(devMockInvoke('travailleur_create', { ...base, dateNaissance: '1985-02-30' }))
      .rejects.toMatch(/^Date de naissance : le 30\/02\/1985 n'existe pas/);
    await expect(devMockInvoke('travailleur_create', { ...base, dateNaissance: '0985-02-03' }))
      .rejects.toMatch(/l'année 985 n'est pas plausible/);
  });

  it('rejette un SIRET dont la clé de Luhn est fausse', async () => {
    await expect(devMockInvoke('etablissement_create', { denomination: 'Clinique', siret: '123 456 789 00016' }))
      .rejects.toMatch(/clé de contrôle incorrecte/);
  });

  it('rejette un email sans domaine', async () => {
    await expect(devMockInvoke('travailleur_create', { ...base, email: 'marie@clinique' }))
      .rejects.toMatch(/il manque le domaine/);
  });

  it('refuse un numéro de série déjà utilisé', async () => {
    await devMockInvoke('appareil_create', { etablissementId: 1, designation: 'Salle 1', numeroSerie: 'SN-42', utilisationPartagee: 0 });
    await expect(devMockInvoke('appareil_create', { etablissementId: 1, designation: 'Salle 2', numeroSerie: ' sn-42 ', utilisationPartagee: 0 }))
      .rejects.toMatch(/^Un appareil avec ce numéro de série existe déjà/);
  });
});
