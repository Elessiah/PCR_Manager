import { describe, it, expect, vi, beforeEach } from 'vitest';
import { invoke } from '@tauri-apps/api/core';
import { LectureFichierImpossible, TRANCHE_IMPORT, TransmissionAbandonnee, octetsEnBase64, transmettreFichier } from '../importUpload';

const mockInvoke = vi.mocked(invoke);
const JETON = 'a'.repeat(32);

/** Octets déterministes couvrant les 256 valeurs. */
function octets(n: number): Uint8Array<ArrayBuffer> {
  const v = new Uint8Array(new ArrayBuffer(n));
  for (let i = 0; i < n; i++) v[i] = (i * 31 + 7) % 256;
  return v;
}

function base64Attendu(o: Uint8Array): string {
  let s = '';
  for (let i = 0; i < o.length; i++) s += String.fromCharCode(o[i]);
  return btoa(s);
}

describe('importUpload (transmission par morceaux, lot S)', () => {
  beforeEach(() => {
    mockInvoke.mockReset();
    mockInvoke.mockImplementation(async (cmd) => (cmd === 'data_import_fichier_debut' ? JETON : undefined));
  });

  it('octetsEnBase64_toutes_les_tailles_identique_au_base64_standard', () => {
    for (const n of [0, 1, 2, 3, 0x8000 - 1, 0x8000, 0x8000 + 1, 3 * 0x8000 + 2]) {
      const o = octets(n);
      expect(octetsEnBase64(o)).toBe(base64Attendu(o));
    }
  });

  it('transmettreFichier_decoupe_en_tranches_dans_l_ordre_et_rend_l_identifiant', async () => {
    const contenu = octets(TRANCHE_IMPORT * 2 + 10);
    const progression: number[] = [];
    const fichier = await transmettreFichier(new File([contenu], 'sauvegarde.pcrexp'), p => progression.push(p));

    expect(fichier).toBe(JETON);
    const ajouts = mockInvoke.mock.calls.filter(([cmd]) => cmd === 'data_import_fichier_ajouter');
    expect(ajouts).toHaveLength(3);
    const recu = ajouts.map(([, a]) => atob((a as { morceau: string }).morceau)).join('');
    expect(recu.length).toBe(contenu.length);
    expect(btoa(recu)).toBe(base64Attendu(contenu));
    for (const [, a] of ajouts) expect((a as { fichier: string }).fichier).toBe(JETON);
    expect(progression[0]).toBe(0);
    expect(progression[progression.length - 1]).toBe(100);
    expect(mockInvoke.mock.calls.some(([cmd]) => cmd === 'data_import_fichier_abandonner')).toBe(false);
  });

  it('transmettreFichier_echec_d_un_morceau_fichier_partiel_supprime', async () => {
    mockInvoke.mockImplementation(async (cmd) => {
      if (cmd === 'data_import_fichier_debut') return JETON;
      if (cmd === 'data_import_fichier_ajouter') throw 'Espace disque insuffisant';
      return undefined;
    });
    await expect(transmettreFichier(new File([octets(100)], 'sauvegarde.pcrexp'))).rejects.toBe('Espace disque insuffisant');
    expect(mockInvoke).toHaveBeenCalledWith('data_import_fichier_abandonner', { fichier: JETON });
  });

  it('transmettreFichier_lecture_impossible_erreur_dediee_et_fichier_partiel_supprime', async () => {
    const original = FileReader.prototype.readAsArrayBuffer;
    FileReader.prototype.readAsArrayBuffer = function (this: FileReader) {
      setTimeout(() => this.onerror?.(new ProgressEvent('error') as ProgressEvent<FileReader>), 0);
    };
    try {
      await expect(transmettreFichier(new File([octets(10)], 'sauvegarde.pcrexp'))).rejects.toBeInstanceOf(LectureFichierImpossible);
    } finally {
      FileReader.prototype.readAsArrayBuffer = original;
    }
    expect(mockInvoke).toHaveBeenCalledWith('data_import_fichier_abandonner', { fichier: JETON });
  });

  it('transmettreFichier_page_quittee_arrete_la_transmission_et_supprime_le_fichier_partiel', async () => {
    let monte = true;
    const contenu = octets(TRANCHE_IMPORT * 3);
    // Page quittée après la première tranche.
    const transmission = transmettreFichier(new File([contenu], 'sauvegarde.pcrexp'), p => { if (p > 0) monte = false; }, () => monte);
    await expect(transmission).rejects.toBeInstanceOf(TransmissionAbandonnee);
    expect(mockInvoke.mock.calls.filter(([cmd]) => cmd === 'data_import_fichier_ajouter')).toHaveLength(1);
    expect(mockInvoke).toHaveBeenCalledWith('data_import_fichier_abandonner', { fichier: JETON });
  });
});
