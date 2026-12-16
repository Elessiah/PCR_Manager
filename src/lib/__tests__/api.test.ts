import { describe, it, expect, beforeEach, vi } from 'vitest';
import { api } from '../api';
import { invoke } from '@tauri-apps/api/core';
import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';

vi.mocked(invoke);

describe('api', () => {
  beforeEach(() => {
    vi.mocked(invoke).mockReset();
  });

  describe('commandes sans session retirées (lot W7)', () => {
    it('n\'expose plus ping, init_db ni totp_available', () => {
      expect(api).not.toHaveProperty('ping');
      expect(api).not.toHaveProperty('db');
      const source = readFileSync(resolve(__dirname, '../api.ts'), 'utf8');
      expect(source).not.toMatch(/'(ping|init_db|totp_available)'/);
    });
  });

  describe('etablissement', () => {
    it('should call invoke with etablissement_list', async () => {
      vi.mocked(invoke).mockResolvedValue([]);
      await api.etablissement.list();
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('etablissement_list');
    });

    it('should call invoke with etablissement_get for get method', async () => {
      vi.mocked(invoke).mockResolvedValue({ id: 1 });
      await api.etablissement.get(1);
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('etablissement_get', { id: 1 });
    });

    it('should call invoke with etablissement_create for create method', async () => {
      vi.mocked(invoke).mockResolvedValue(1);
      const input = { denomination: 'Test Corp' };
      await api.etablissement.create(input);
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('etablissement_create', input);
    });
  });

  describe('travailleur', () => {
    it('should call invoke with travailleur_list', async () => {
      vi.mocked(invoke).mockResolvedValue([]);
      await api.travailleur.list(2);
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('travailleur_list', { etablissementId: 2 });
    });

    it('should call invoke with travailleur_get for get method', async () => {
      vi.mocked(invoke).mockResolvedValue({ id: 1 });
      await api.travailleur.get(1);
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('travailleur_get', { id: 1 });
    });

    it('should call invoke with travailleur_create for create method', async () => {
      vi.mocked(invoke).mockResolvedValue(1);
      const input = {
        etablissementId: 1,
        nom: 'Dupont',
        prenom: 'Jean',
      };
      await api.travailleur.create(input);
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('travailleur_create', input);
    });
  });

  describe('habilitation', () => {
    it('should call invoke with habilitation_compute', async () => {
      vi.mocked(invoke).mockResolvedValue({
        statut: 'validee',
        details: {
          formation_rp_ok: true,
          dosimetries_ok: true,
          competences_ok: true,
          visite_med_ok: true,
        },
      });
      await api.habilitation.compute(1);
      expect(vi.mocked(invoke)).toHaveBeenCalledWith('habilitation_compute', {
        travailleurId: 1,
      });
    });
  });
});
