// Types de diag-lib.js pour les tests Vitest (le fichier est servi tel quel au téléphone).
export const VERSION_CODE: number
export const CLES_CODE: string[]
export function versionsDepuisUA(ua: string): { ios: string | null; safari: string | null; appareil: string }
export function presenceFonctions(env: unknown): string
export function hex(tampon: ArrayBuffer | Uint8Array): string
export function deHex(s: string): Uint8Array
export function testerSha256(subtle: SubtleCrypto): Promise<boolean>
export function testerHkdf(subtle: SubtleCrypto): Promise<boolean>
export function testerAesGcm(subtle: SubtleCrypto): Promise<boolean>
export function testerEcdh(subtle: SubtleCrypto): Promise<boolean>
export function identifiantSession(octets: ArrayLike<number>): string
export function originePersistance(
  entree: { session?: string } | null | undefined,
  session: string,
): 'nouvelle' | 'meme-session' | 'precedente'
export function serviceWorkerEnPlace(enregistre: boolean, controleur: boolean): boolean
export function construireCode(resultats: Record<string, unknown>): string
export function sonder(
  fetchFn: (url: string, init: RequestInit) => Promise<unknown>,
  url: string,
  delaiMs: number,
): Promise<boolean>
