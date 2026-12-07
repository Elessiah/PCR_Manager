// @vitest-environment node
// Page de diagnostic du lot P1 (outils/diagnostic-telephone/web) : servie par le Mac à l'iPhone,
// hors de l'application. Ces tests vérifient ses fonctions pures et les vecteurs de test
// cryptographiques sur l'implémentation Web Crypto de Node (même API que Safari).
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { webcrypto } from 'node:crypto'
import { describe, expect, it, vi } from 'vitest'
import {
  CLES_CODE,
  construireCode,
  identifiantSession,
  originePersistance,
  serviceWorkerEnPlace,
  deHex,
  hex,
  presenceFonctions,
  sonder,
  testerAesGcm,
  testerEcdh,
  testerHkdf,
  testerSha256,
  versionsDepuisUA,
} from '../../outils/diagnostic-telephone/web/diag-lib.js'

const subtle = webcrypto.subtle as unknown as SubtleCrypto
const WEB = resolve(__dirname, '../../outils/diagnostic-telephone/web')
const lire = (f: string) => readFileSync(resolve(WEB, f), 'utf8')

describe('versionsDepuisUA', () => {
  it('lit iOS et Safari d’un iPhone dans Safari', () => {
    const ua =
      'Mozilla/5.0 (iPhone; CPU iPhone OS 18_1_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.1.1 Mobile/15E148 Safari/604.1'
    expect(versionsDepuisUA(ua)).toEqual({ ios: '18.1.1', safari: '18.1.1', appareil: 'iPhone' })
  })

  it('lit iOS sans « Version/ » (application d’écran d’accueil)', () => {
    const ua = 'Mozilla/5.0 (iPhone; CPU iPhone OS 17_5 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like Gecko) Mobile/15E148'
    expect(versionsDepuisUA(ua)).toEqual({ ios: '17.5', safari: null, appareil: 'iPhone' })
  })

  it('signale un agent sans version d’iOS (iPad en mode bureau, autre navigateur)', () => {
    const ipadBureau =
      'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/17.4 Safari/605.1.15'
    expect(versionsDepuisUA(ipadBureau)).toEqual({ ios: null, safari: '17.4', appareil: 'Mac' })
    expect(versionsDepuisUA('')).toEqual({ ios: null, safari: null, appareil: 'autre' })
  })
})

describe('presenceFonctions', () => {
  it('marque chaque API présente ou absente', () => {
    const complet = {
      crypto: { subtle: {} },
      indexedDB: {},
      navigator: { serviceWorker: {}, mediaDevices: { getUserMedia: () => undefined } },
      AbortController: function () {},
      TextEncoder: function () {},
    }
    expect(presenceFonctions(complet)).toBe('SIWMAT-')
    expect(presenceFonctions({ ...complet, BarcodeDetector: function () {} })).toBe('SIWMATb')
    expect(presenceFonctions({})).toBe('-------')
    expect(presenceFonctions(undefined)).toBe('-------')
  })
})

describe('vecteurs cryptographiques', () => {
  it('hex / deHex', () => {
    expect(hex(deHex('00ff10ab'))).toBe('00ff10ab')
  })

  it('SHA-256, HKDF, AES-GCM et ECDH réussissent sur une implémentation conforme', async () => {
    expect(await testerSha256(subtle)).toBe(true)
    expect(await testerHkdf(subtle)).toBe(true)
    expect(await testerAesGcm(subtle)).toBe(true)
    expect(await testerEcdh(subtle)).toBe(true)
  })

  it('échoue si l’implémentation renvoie un mauvais résultat', async () => {
    const faux = {
      ...subtle,
      digest: async () => new Uint8Array(32).buffer,
      deriveBits: async () => new Uint8Array(42).buffer,
      importKey: subtle.importKey.bind(subtle),
    } as unknown as SubtleCrypto
    expect(await testerSha256(faux)).toBe(false)
    expect(await testerHkdf(faux)).toBe(false)
  })

  it('échoue si une clé privée ECDH est extractible', async () => {
    const extractible = {
      generateKey: (algo: AlgorithmIdentifier, _e: boolean, usages: KeyUsage[]) =>
        subtle.generateKey(algo as EcKeyGenParams, true, usages),
    } as unknown as SubtleCrypto
    expect(await testerEcdh(extractible)).toBe(false)
  })
})

describe('construireCode', () => {
  it('produit un code stable, dans l’ordre documenté, avec « - » pour les tests non faits', () => {
    const code = construireCode({ ID: 'a1b2c3', iOS: '18.1', SC: true, NC2: false, F: 'SIWMAT-', FAM: '4' })
    expect(code.startsWith('PCR-P1 v2 ID=a1b2c3 iOS=18.1 SAF=- APP=- ORIG=- PWA=- SC=1 F=SIWMAT- ')).toBe(true)
    expect(code).toContain(' NC2=0 ')
    expect(code.split(' ')).toHaveLength(2 + CLES_CODE.length)
  })

  it('ne laisse passer que les caractères acceptés par le Mac', () => {
    const code = construireCode({ iOS: '<b>18 1</b>', APP: 'i Phone;' })
    expect(code).toMatch(/^[A-Za-z0-9 .=+-]+$/)
    expect(code).toContain('iOS=b181b')
  })

  it('reste sous la longueur maximale acceptée par le Mac (512)', () => {
    const tout: Record<string, string> = {}
    CLES_CODE.forEach((c) => (tout[c] = '18.1.1'))
    expect(construireCode(tout).length).toBeLessThan(512)
  })
})

describe('sonder', () => {
  it('vrai si la requête aboutit, faux si elle échoue', async () => {
    const ok = vi.fn(async () => ({}))
    expect(await sonder(ok, 'https://mac.local:47821/diag/ping', 1000)).toBe(true)
    expect(ok).toHaveBeenCalledWith(
      'https://mac.local:47821/diag/ping',
      expect.objectContaining({ mode: 'no-cors', cache: 'no-store', credentials: 'omit' }),
    )
    expect(await sonder(async () => Promise.reject(new TypeError('TLS')), 'https://x', 1000)).toBe(false)
  })

  it('faux après le délai si la connexion ne répond pas', async () => {
    const jamais = () => new Promise<unknown>(() => undefined)
    expect(await sonder(jamais, 'https://x', 20)).toBe(false)
  })
})

describe('fichiers servis au téléphone', () => {
  const fichiers = ['index.html', 'diag.js', 'diag-lib.js', 'sw.js', 'diag.css', 'manifest.webmanifest']

  it('aucune ressource distante, aucun stockage de saisie', () => {
    for (const f of fichiers) {
      const t = lire(f)
      expect(t, f).not.toMatch(/https?:\/\/[a-z0-9]/i)
      expect(t, f).not.toMatch(/localStorage|sessionStorage|document\.cookie|clipboard/)
      expect(t, f).not.toMatch(/\beval\(|new Function/)
    }
  })

  it('index.html : ni script ni style en ligne (CSP script-src self)', () => {
    const html = lire('index.html')
    expect(html).not.toMatch(/<script>|<script[^>]*>[^<]+<\/script>/)
    expect(html).not.toMatch(/\son[a-z]+=/i)
    expect(html).not.toMatch(/style=/)
    expect(html).toContain('<script type="module" src="/diag.js"></script>')
  })

  it('le service worker ne met en cache que la coquille statique', () => {
    const sw = lire('sw.js')
    expect(sw).not.toContain("'/diag/")
    expect(sw).toMatch(/COQUILLE\.indexOf\(url\.pathname\) === -1\) return/)
  })
})

describe('identifiant, persistance et service worker', () => {
  it('identifiant de session en hexadécimal sur 2 caractères par octet', () => {
    expect(identifiantSession([0, 15, 16, 255])).toBe('000f10ff')
    expect(identifiantSession(new Uint8Array(3))).toHaveLength(6)
  })

  it('IDBP ne compte que la clé rangée par un chargement précédent', () => {
    expect(originePersistance(undefined, 'abc')).toBe('nouvelle')
    expect(originePersistance(null, 'abc')).toBe('nouvelle')
    // « Relancer les tests » sans fermer l'application : même chargement, rien de prouvé.
    expect(originePersistance({ session: 'abc' }, 'abc')).toBe('meme-session')
    expect(originePersistance({ session: 'def' }, 'abc')).toBe('precedente')
    expect(originePersistance({}, 'abc')).toBe('precedente')
  })

  it('service worker en place hors ligne s’il contrôle déjà la page', () => {
    expect(serviceWorkerEnPlace(false, true)).toBe(true)
    expect(serviceWorkerEnPlace(true, false)).toBe(true)
    expect(serviceWorkerEnPlace(false, false)).toBe(false)
  })
})
