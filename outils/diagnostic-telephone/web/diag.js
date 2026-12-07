// Page de diagnostic servie par le Mac (lot P1). Aucune donnée : seulement des tests techniques.
// Seul stockage : une clé de test non extractible dans IndexedDB (base « pcr-diagnostic »),
// effaçable par le bouton « Effacer les clés de test ».
import {
  construireCode, identifiantSession, originePersistance, presenceFonctions, serviceWorkerEnPlace,
  sonder, testerAesGcm, testerEcdh, testerHkdf, testerSha256, versionsDepuisUA,
} from './diag-lib.js'

const DELAI_SONDE_MS = 8000
const BASE = 'pcr-diagnostic'
const MAGASIN = 'cles'

// Un identifiant par chargement de page (getRandomValues existe même hors contexte sécurisé).
const SESSION = identifiantSession(crypto.getRandomValues(new Uint8Array(3)))
const resultats = { ID: SESSION }

const LIBELLES = {
  SC: 'Contexte sécurisé (HTTPS approuvé)',
  PWA: 'Ouvert depuis l’écran d’accueil',
  SHA: 'Web Crypto : SHA-256',
  ECDH: 'Web Crypto : ECDH P-256 (clé non extractible)',
  HKDF: 'Web Crypto : HKDF-SHA-256',
  GCM: 'Web Crypto : AES-256-GCM',
  IDB: 'Clé non extractible rangée dans IndexedDB',
  IDBP: 'Clé retrouvée après fermeture de l’application',
  SW: 'Service worker installé',
  SWC: 'Page contrôlée par le service worker',
  HL: 'Page ouverte sans le Mac (hors ligne)',
  CAM: 'Caméra',
  LOC: 'Nom .local du Mac joignable',
  IP: 'Adresse IP du Mac joignable (option B)',
  NC1: 'Autorité 2 (contrainte compatible) acceptée',
  NC2: 'Autorité 3 (contrainte incompatible) acceptée par le nom',
  NC2IP: 'Autorité 3 (contrainte incompatible) acceptée par l’IP',
  POST: 'Envoi POST avec en-tête Origin accepté',
}

// NC2 et NC2IP : « 0 » est le résultat attendu si iOS applique Name Constraints.
const INVERSES = { NC2: true, NC2IP: true }

function el(id) {
  return document.getElementById(id)
}

function afficher() {
  const liste = el('liste')
  while (liste.firstChild) liste.removeChild(liste.firstChild)
  Object.keys(LIBELLES).forEach(function (cle) {
    const li = document.createElement('li')
    const v = resultats[cle]
    const etat = document.createElement('span')
    if (v === true || v === false) {
      const bon = INVERSES[cle] ? !v : v
      etat.className = bon ? 'ok' : 'ko'
      etat.textContent = (v ? 'OUI' : 'NON') + (INVERSES[cle] ? (bon ? ' (attendu)' : ' (inattendu)') : '')
    } else {
      etat.className = 'na'
      etat.textContent = v === undefined || v === null ? '—' : String(v)
    }
    li.appendChild(document.createTextNode(LIBELLES[cle] + ' : '))
    li.appendChild(etat)
    liste.appendChild(li)
  })
  el('code').textContent = construireCode(resultats)
}

async function essayer(cle, fn) {
  try {
    resultats[cle] = await fn()
  } catch (_e) {
    resultats[cle] = false
  }
  afficher()
}

// ── IndexedDB : clé ECDH non extractible ───────────────────────────────────────────────────
function ouvrirBase() {
  return new Promise(function (ok, ko) {
    const req = indexedDB.open(BASE, 1)
    req.onupgradeneeded = function () { req.result.createObjectStore(MAGASIN) }
    req.onsuccess = function () { ok(req.result) }
    req.onerror = function () { ko(req.error) }
  })
}

function operation(base, mode, fn) {
  return new Promise(function (ok, ko) {
    const tx = base.transaction(MAGASIN, mode)
    const req = fn(tx.objectStore(MAGASIN))
    tx.oncomplete = function () { ok(req.result) }
    tx.onerror = function () { ko(tx.error) }
    tx.onabort = function () { ko(tx.error) }
  })
}

async function cleUtilisable(entree) {
  if (!entree || !entree.privee || entree.privee.extractable !== false) return false
  const autre = await crypto.subtle.generateKey({ name: 'ECDH', namedCurve: 'P-256' }, false, ['deriveBits'])
  const bits = await crypto.subtle.deriveBits({ name: 'ECDH', public: autre.publicKey }, entree.privee, 256)
  return bits.byteLength === 32
}

async function testerIndexedDb() {
  const base = await ouvrirBase()
  try {
    const precedente = await operation(base, 'readonly', function (m) { return m.get('persistance') })
    const origine = originePersistance(precedente, SESSION)
    if (origine === 'precedente') {
      resultats.IDBP = await cleUtilisable(precedente)
    } else {
      // Rien, ou clé rangée par ce même chargement (« Relancer les tests ») : non prouvé.
      resultats.IDBP = null
      if (origine === 'nouvelle') {
        const p = await crypto.subtle.generateKey({ name: 'ECDH', namedCurve: 'P-256' }, false, ['deriveBits'])
        await operation(base, 'readwrite', function (m) {
          return m.put({ privee: p.privateKey, publique: p.publicKey, session: SESSION }, 'persistance')
        })
      }
    }
    const paire = await crypto.subtle.generateKey({ name: 'ECDH', namedCurve: 'P-256' }, false, ['deriveBits'])
    await operation(base, 'readwrite', function (m) {
      return m.put({ privee: paire.privateKey, publique: paire.publicKey }, 'essai')
    })
    const relue = await operation(base, 'readonly', function (m) { return m.get('essai') })
    const ok = await cleUtilisable(relue)
    await operation(base, 'readwrite', function (m) { return m.delete('essai') })
    return ok
  } finally {
    base.close()
  }
}

function effacerCles() {
  const req = indexedDB.deleteDatabase(BASE)
  req.onsuccess = function () { el('effacement').textContent = 'Clés de test effacées.' }
  req.onerror = function () { el('effacement').textContent = 'Effacement impossible.' }
  req.onblocked = function () { el('effacement').textContent = 'Fermez les autres onglets du diagnostic puis recommencez.' }
}

// ── Service worker ─────────────────────────────────────────────────────────────────────────
async function testerServiceWorker() {
  if (!navigator.serviceWorker) {
    resultats.SW = false
    resultats.SWC = false
    return
  }
  let enregistre = false
  try {
    await navigator.serviceWorker.register('/sw.js', { scope: '/' })
    await navigator.serviceWorker.ready
    enregistre = true
  } catch (_e) {
    // Hors ligne (Mac arrêté), la mise à jour du script échoue alors que le service worker
    // déjà installé sert la page : il est bien en place s'il contrôle la page.
  }
  resultats.SW = serviceWorkerEnPlace(enregistre, !!navigator.serviceWorker.controller)
  resultats.SWC = !!navigator.serviceWorker.controller
  if (!resultats.SWC) {
    navigator.serviceWorker.addEventListener('controllerchange', function () {
      resultats.SWC = true
      afficher()
    })
  }
}

// ── Caméra ─────────────────────────────────────────────────────────────────────────────────
async function testerCamera() {
  const video = el('video')
  let flux = null
  try {
    flux = await navigator.mediaDevices.getUserMedia({ video: { facingMode: { ideal: 'environment' } }, audio: false })
    video.hidden = false
    video.srcObject = flux
    await video.play()
    const debut = Date.now()
    while (video.videoWidth === 0 && Date.now() - debut < 5000) {
      await new Promise(function (r) { setTimeout(r, 100) })
    }
    resultats.CAM = video.videoWidth > 0
    await new Promise(function (r) { setTimeout(r, 1500) })
  } catch (_e) {
    resultats.CAM = false
  } finally {
    if (flux) flux.getTracks().forEach(function (t) { t.stop() })
    video.srcObject = null
    video.hidden = true
  }
  afficher()
  envoyer()
}

// ── Réseau ─────────────────────────────────────────────────────────────────────────────────
async function lireConfig() {
  const r = await fetch('/diag/config.json', { cache: 'no-store' })
  if (!r.ok) throw new Error('config')
  return r.json()
}

async function testerReseau(config) {
  const o = function (hote, port) { return 'https://' + hote + ':' + port + '/diag/ping' }
  const ip = config.ipv4 && config.ipv4.length ? config.ipv4[0] : null
  const p = config.ports
  const sondes = [
    sonder(fetch, o(config.hote, p.principal), DELAI_SONDE_MS),
    ip ? sonder(fetch, o(ip, p.principal), DELAI_SONDE_MS) : Promise.resolve(null),
    sonder(fetch, o(config.hote, p.compatible), DELAI_SONDE_MS),
    sonder(fetch, o(config.hote, p.incompatible), DELAI_SONDE_MS),
    ip ? sonder(fetch, o(ip, p.incompatible), DELAI_SONDE_MS) : Promise.resolve(null),
  ]
  const r = await Promise.all(sondes)
  resultats.LOC = r[0]
  resultats.IP = r[1]
  resultats.NC1 = r[2]
  resultats.NC2 = r[3]
  resultats.NC2IP = r[4]
  afficher()
}

async function testerPost() {
  const r = await fetch('/diag/connexion', { method: 'POST', cache: 'no-store', body: '' })
  if (!r.ok) return false
  const j = await r.json()
  resultats.FAM = j.famille === 'IPv6' ? '6' : '4'
  resultats.ORIG = j.hote === 'ip' ? 'ip' : 'local'
  return true
}

function envoyer() {
  const code = construireCode(resultats)
  return fetch('/diag/resultat', {
    method: 'POST',
    cache: 'no-store',
    headers: { 'Content-Type': 'text/plain' },
    body: code,
  }).then(
    function (r) { el('envoi').textContent = r.ok ? 'Code reçu par le Mac.' : 'Le Mac a refusé le code.' },
    function () { el('envoi').textContent = 'Mac non joignable : recopiez le code à la main.' },
  )
}

// ── Déroulé ────────────────────────────────────────────────────────────────────────────────
async function lancer() {
  const v = versionsDepuisUA(navigator.userAgent)
  resultats.iOS = v.ios
  resultats.SAF = v.safari
  resultats.APP = v.appareil
  resultats.SC = window.isSecureContext === true
  resultats.F = presenceFonctions(window)
  const autonome = navigator.standalone === true ||
    (window.matchMedia && window.matchMedia('(display-mode: standalone)').matches)
  resultats.PWA = autonome
  el('etat-pwa').hidden = false
  el('consigne-pwa').textContent = autonome
    ? 'Ouvert depuis l’icône de l’écran d’accueil : les tests ci-dessous valent pour la saisie.'
    : 'Ouvert dans Safari : touchez Partager › « Sur l’écran d’accueil », puis rouvrez le diagnostic depuis l’icône.'
  afficher()

  const subtle = window.crypto && window.crypto.subtle
  if (subtle) {
    await essayer('SHA', function () { return testerSha256(subtle) })
    await essayer('ECDH', function () { return testerEcdh(subtle) })
    await essayer('HKDF', function () { return testerHkdf(subtle) })
    await essayer('GCM', function () { return testerAesGcm(subtle) })
  } else {
    resultats.SHA = resultats.ECDH = resultats.HKDF = resultats.GCM = false
  }
  if (window.indexedDB && subtle) await essayer('IDB', testerIndexedDb)
  else resultats.IDB = false
  await testerServiceWorker()
  afficher()

  let macJoignable = true
  try {
    const config = await lireConfig()
    await essayer('POST', testerPost)
    await testerReseau(config)
  } catch (_e) {
    macJoignable = false
  }
  // Page affichée par le service worker alors que le Mac ne répond pas : la coquille vient du
  // cache (test « hors ligne » du guide). Sans service worker, rien n'est conclu.
  const controle = !!(navigator.serviceWorker && navigator.serviceWorker.controller)
  resultats.HL = !macJoignable && controle ? true : null
  afficher()
  if (macJoignable) await envoyer()
  else el('envoi').textContent = 'Mac non joignable : recopiez le code à la main.'
}

function demarrer() {
  el('chargement').hidden = true
  el('bouton-camera').addEventListener('click', testerCamera)
  el('bouton-relancer').addEventListener('click', lancer)
  el('bouton-envoyer').addEventListener('click', envoyer)
  el('bouton-effacer').addEventListener('click', effacerCles)
  lancer()
}

demarrer()
