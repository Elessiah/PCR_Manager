// Service worker du diagnostic : met en cache la coquille statique seulement (jamais /diag/*).
// Réseau d'abord (le Mac peut avoir changé d'adresse), cache si le Mac ne répond pas.
const CACHE = 'pcr-diagnostic-v1'
const COQUILLE = ['/', '/diag.js', '/diag-lib.js', '/diag.css', '/manifest.webmanifest', '/icone.png']

self.addEventListener('install', function (e) {
  e.waitUntil(caches.open(CACHE).then(function (c) { return c.addAll(COQUILLE) }).then(function () {
    return self.skipWaiting()
  }))
})

self.addEventListener('activate', function (e) {
  e.waitUntil(caches.keys().then(function (cles) {
    return Promise.all(cles.filter(function (k) { return k !== CACHE }).map(function (k) { return caches.delete(k) }))
  }).then(function () { return self.clients.claim() }))
})

self.addEventListener('fetch', function (e) {
  const url = new URL(e.request.url)
  if (e.request.method !== 'GET' || url.origin !== self.location.origin) return
  if (COQUILLE.indexOf(url.pathname) === -1) return
  e.respondWith(fetch(e.request).then(function (r) {
    if (r.ok) {
      const copie = r.clone()
      caches.open(CACHE).then(function (c) { return c.put(url.pathname, copie) })
    }
    return r
  }).catch(function () {
    return caches.match(url.pathname).then(function (r) { return r || Response.error() })
  }))
})
