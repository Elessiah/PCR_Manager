// Fonctions pures du diagnostic (testées par Vitest : src/test/diagnostic-telephone.test.ts).
// Aucune donnée, aucun stockage, aucun appel réseau ici.

export const VERSION_CODE = 2

/** Version d'iOS et de Safari lues dans l'agent utilisateur (null si absentes). */
export function versionsDepuisUA(ua) {
  const texte = String(ua || '')
  const os = /(?:iPhone|CPU) OS (\d+)_(\d+)(?:_(\d+))?/.exec(texte)
  const safari = /Version\/(\d+(?:\.\d+){0,2})/.exec(texte)
  let appareil = 'autre'
  if (/iPhone/.test(texte)) appareil = 'iPhone'
  else if (/iPad/.test(texte)) appareil = 'iPad'
  else if (/Macintosh/.test(texte)) appareil = 'Mac'
  return {
    ios: os ? os[1] + '.' + os[2] + (os[3] ? '.' + os[3] : '') : null,
    safari: safari ? safari[1] : null,
    appareil: appareil,
  }
}

/**
 * Présence des API dont la saisie aura besoin (repli : chaque absence est visible dans le code).
 * S = crypto.subtle, I = indexedDB, W = service worker, M = caméra (getUserMedia),
 * A = AbortController, T = TextEncoder ; b = BarcodeDetector (information pour le lot P4).
 */
export function presenceFonctions(env) {
  const e = env || {}
  const nav = e.navigator || {}
  const marque = function (present, lettre) { return present ? lettre : '-' }
  return (
    marque(!!(e.crypto && e.crypto.subtle), 'S') +
    marque(!!e.indexedDB, 'I') +
    marque(!!nav.serviceWorker, 'W') +
    marque(!!(nav.mediaDevices && typeof nav.mediaDevices.getUserMedia === 'function'), 'M') +
    marque(typeof e.AbortController === 'function', 'A') +
    marque(typeof e.TextEncoder === 'function', 'T') +
    marque(typeof e.BarcodeDetector === 'function', 'b')
  )
}

export function hex(tampon) {
  const octets = new Uint8Array(tampon)
  let s = ''
  for (let i = 0; i < octets.length; i++) s += (octets[i] < 16 ? '0' : '') + octets[i].toString(16)
  return s
}

export function deHex(s) {
  const r = new Uint8Array(s.length / 2)
  for (let i = 0; i < r.length; i++) r[i] = parseInt(s.substr(i * 2, 2), 16)
  return r
}

function egaux(a, b) {
  return hex(a) === hex(b)
}

/** SHA-256("abc") (FIPS 180-2). */
export async function testerSha256(subtle) {
  const h = await subtle.digest('SHA-256', new Uint8Array([0x61, 0x62, 0x63]))
  return hex(h) === 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad'
}

/** HKDF-SHA-256, RFC 5869 cas de test 1. */
export async function testerHkdf(subtle) {
  const ikm = deHex('0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b0b')
  const sel = deHex('000102030405060708090a0b0c')
  const info = deHex('f0f1f2f3f4f5f6f7f8f9')
  const cle = await subtle.importKey('raw', ikm, 'HKDF', false, ['deriveBits'])
  const okm = await subtle.deriveBits({ name: 'HKDF', hash: 'SHA-256', salt: sel, info: info }, cle, 42 * 8)
  return (
    hex(okm) ===
    '3cb25f25faacd57a90434f64d0362f2a2d2d0a90cf1a5a4c5db02d56ecc4c5bf34007208d5b887185865'
  )
}

/**
 * AES-256-GCM : vecteur 14 de la spécification GCM (clé, IV et texte nuls), puis aller-retour
 * avec données associées et refus d'un message modifié.
 */
export async function testerAesGcm(subtle) {
  const cleNulle = await subtle.importKey('raw', new Uint8Array(32), 'AES-GCM', false, ['encrypt', 'decrypt'])
  const chiffre = await subtle.encrypt({ name: 'AES-GCM', iv: new Uint8Array(12) }, cleNulle, new Uint8Array(16))
  if (hex(chiffre) !== 'cea7403d4d606b6e074ec5d3baf39d18' + 'd0d1c8a799996bf0265b98b5d48ab919') return false

  const cle = await subtle.generateKey({ name: 'AES-GCM', length: 256 }, false, ['encrypt', 'decrypt'])
  const iv = new Uint8Array(12)
  iv[11] = 1
  const aad = new Uint8Array([1, 2, 3])
  const clair = new Uint8Array([10, 20, 30, 40])
  const c = new Uint8Array(await subtle.encrypt({ name: 'AES-GCM', iv: iv, additionalData: aad }, cle, clair))
  const d = await subtle.decrypt({ name: 'AES-GCM', iv: iv, additionalData: aad }, cle, c)
  if (!egaux(d, clair)) return false
  c[0] ^= 1
  try {
    await subtle.decrypt({ name: 'AES-GCM', iv: iv, additionalData: aad }, cle, c)
    return false
  } catch (_e) {
    return true
  }
}

/**
 * ECDH P-256 : deux paires (clés privées non extractibles), même secret des deux côtés, clé
 * publique non compressée de 65 octets, export de la clé privée refusé, puis chaîne
 * ECDH → HKDF → AES-GCM comme dans la conception (§ 5.3).
 */
export async function testerEcdh(subtle) {
  const algo = { name: 'ECDH', namedCurve: 'P-256' }
  const a = await subtle.generateKey(algo, false, ['deriveBits'])
  const b = await subtle.generateKey(algo, false, ['deriveBits'])
  if (a.privateKey.extractable !== false) return false
  const ab = await subtle.deriveBits({ name: 'ECDH', public: b.publicKey }, a.privateKey, 256)
  const ba = await subtle.deriveBits({ name: 'ECDH', public: a.publicKey }, b.privateKey, 256)
  if (!egaux(ab, ba)) return false
  const brute = new Uint8Array(await subtle.exportKey('raw', a.publicKey))
  if (brute.length !== 65 || brute[0] !== 4) return false
  try {
    await subtle.exportKey('pkcs8', a.privateKey)
    return false
  } catch (_e) {
    // attendu : clé privée non extractible
  }
  const hkdf = await subtle.importKey('raw', ab, 'HKDF', false, ['deriveKey'])
  const aes = await subtle.deriveKey(
    { name: 'HKDF', hash: 'SHA-256', salt: new Uint8Array(32), info: new Uint8Array([1]) },
    hkdf,
    { name: 'AES-GCM', length: 256 },
    false,
    ['encrypt', 'decrypt'],
  )
  const iv = new Uint8Array(12)
  const c = await subtle.encrypt({ name: 'AES-GCM', iv: iv }, aes, new Uint8Array([7]))
  const d = new Uint8Array(await subtle.decrypt({ name: 'AES-GCM', iv: iv }, aes, c))
  return d.length === 1 && d[0] === 7
}

/** Ordre et clés du code de résultat (documentés dans docs/saisie-telephone-diagnostic.md). */
export const CLES_CODE = [
  'ID', 'iOS', 'SAF', 'APP', 'ORIG', 'PWA', 'SC', 'F', 'SHA', 'ECDH', 'HKDF', 'GCM', 'IDB', 'IDBP',
  'SW', 'SWC', 'HL', 'CAM', 'LOC', 'IP', 'NC1', 'NC2', 'NC2IP', 'FAM', 'POST',
]

/**
 * Identifiant de ce chargement de page (6 caractères hexadécimaux), affiché dans le code : il
 * permet de vérifier que le code lu dans le Terminal vient bien de CET iPhone.
 */
export function identifiantSession(octets) {
  let s = ''
  for (let i = 0; i < octets.length; i++) s += (octets[i] < 16 ? '0' : '') + octets[i].toString(16)
  return s
}

/**
 * Clé de persistance relue dans IndexedDB : « nouvelle » (aucune), « meme-session » (rangée
 * par ce même chargement de page, ex. « Relancer les tests » : ne prouve rien) ou
 * « precedente » (rangée avant la fermeture de l'application : c'est ce que mesure IDBP).
 */
export function originePersistance(entree, session) {
  if (!entree) return 'nouvelle'
  return entree.session === session ? 'meme-session' : 'precedente'
}

/** Service worker en place : enregistré maintenant, OU déjà contrôleur (cas hors ligne). */
export function serviceWorkerEnPlace(enregistre, controleur) {
  return !!enregistre || !!controleur
}

function valeur(v) {
  if (v === true) return '1'
  if (v === false) return '0'
  if (v === null || v === undefined || v === '') return '-'
  return String(v).replace(/[^A-Za-z0-9.+-]/g, '')
}

/** Code compact à recopier (caractères acceptés par le Mac : lettres, chiffres, « .=+- »). */
export function construireCode(resultats) {
  const r = resultats || {}
  const parties = ['PCR-P1', 'v' + VERSION_CODE]
  for (let i = 0; i < CLES_CODE.length; i++) {
    parties.push(CLES_CODE[i] + '=' + valeur(r[CLES_CODE[i]]))
  }
  return parties.join(' ')
}

/** Sonde une origine : vrai si la connexion TLS a abouti (réponse opaque), faux sinon. */
export function sonder(fetchFn, url, delaiMs) {
  return new Promise(function (resoudre) {
    let fini = false
    const controle = typeof AbortController === 'function' ? new AbortController() : null
    const minuterie = setTimeout(function () {
      if (controle) controle.abort()
      if (!fini) { fini = true; resoudre(false) }
    }, delaiMs)
    const options = { mode: 'no-cors', cache: 'no-store', credentials: 'omit' }
    if (controle) options.signal = controle.signal
    fetchFn(url, options).then(
      function () { if (!fini) { fini = true; clearTimeout(minuterie); resoudre(true) } },
      function () { if (!fini) { fini = true; clearTimeout(minuterie); resoudre(false) } },
    )
  })
}
