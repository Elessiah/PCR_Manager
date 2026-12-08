// Transmission par morceaux du fichier à importer (lot S) : la sauvegarde n'est jamais lue en
// entier en mémoire. Chaque tranche de 4 Mo est lue (`File.slice` + `FileReader`, disponibles
// dans Safari 13 ; `Blob.arrayBuffer` ne l'est pas), encodée en base64 et ajoutée au fichier
// en cours côté Rust (dossier de l'application, la sauvegarde reste chiffrée).
import { api } from '../../lib/api';

/** Taille d'une tranche lue puis transmise (le backend accepte 16 Mo au plus par morceau). */
export const TRANCHE_IMPORT = 4 * 1024 * 1024;

/** Base64 d'octets, par blocs (aucune chaîne intermédiaire caractère par caractère). */
export function octetsEnBase64(octets: Uint8Array): string {
  const BLOC = 0x8000;
  const parties: string[] = [];
  for (let i = 0; i < octets.length; i += BLOC) {
    const bloc = octets.subarray(i, i + BLOC);
    parties.push(String.fromCharCode.apply(null, bloc as unknown as number[]));
  }
  return btoa(parties.join(''));
}

/** Lit une tranche du fichier (FileReader : Safari 13). */
export function lireTranche(blob: Blob): Promise<Uint8Array> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(new Uint8Array(reader.result as ArrayBuffer));
    reader.onerror = () => reject(new Error('lecture impossible'));
    reader.readAsArrayBuffer(blob);
  });
}

/** Erreur de lecture du fichier choisi (disque retiré, fichier déplacé…). */
export class LectureFichierImpossible extends Error {}

/** Transmission arrêtée (page quittée) : le fichier partiel est supprimé. */
export class TransmissionAbandonnee extends Error {}

/**
 * Transmet `file` au backend par tranches ; `onProgression` reçoit le pourcentage transmis.
 * Rend l'identifiant du fichier en cours (à passer à l'analyse et à l'import). En cas d'échec,
 * ou si `continuer` rend `false` (page quittée), le fichier partiel est supprimé côté Rust.
 */
export async function transmettreFichier(
  file: File,
  onProgression?: (pourcent: number) => void,
  continuer: () => boolean = () => true,
): Promise<string> {
  const fichier = await api.data.importFichierDebut();
  try {
    onProgression?.(0);
    for (let debut = 0; debut < file.size; debut += TRANCHE_IMPORT) {
      if (!continuer()) throw new TransmissionAbandonnee();
      let octets: Uint8Array;
      try {
        octets = await lireTranche(file.slice(debut, Math.min(debut + TRANCHE_IMPORT, file.size)));
      } catch {
        throw new LectureFichierImpossible();
      }
      await api.data.importFichierAjouter({ fichier, morceau: octetsEnBase64(octets) });
      onProgression?.(Math.min(100, Math.floor(((debut + octets.length) * 100) / file.size)));
    }
    return fichier;
  } catch (err) {
    await api.data.importFichierAbandonner(fichier).catch(() => undefined);
    throw err;
  }
}
