// Aperçu `npm run dev` (mode mock, sans backend Rust) accessible depuis un
// autre PC, UNIQUEMENT via le réseau privé Tailscale.
//
// Le serveur Vite écoute sur l'adresse Tailscale de ce PC (plage 100.64.0.0/10)
// et jamais sur 0.0.0.0 : il n'est joignable ni depuis le réseau local ni depuis
// internet. S'il n'y a pas d'adresse Tailscale, le script refuse de démarrer.
//
// Usage : npm run dev:remote  →  ouvrir http://<IP Tailscale>:1420 sur l'autre PC.
import { networkInterfaces } from 'node:os'
import { createServer } from 'vite'

/** Adresse IPv4 dans la plage CGNAT utilisée par Tailscale (100.64.0.0/10). */
function isTailscaleIPv4(address) {
  const parts = address.split('.').map(Number)
  return parts.length === 4 && parts[0] === 100 && parts[1] >= 64 && parts[1] <= 127
}

function findTailscaleAddress() {
  const candidates = []
  for (const [name, addrs] of Object.entries(networkInterfaces())) {
    for (const a of addrs ?? []) {
      if (a.family === 'IPv4' && !a.internal && isTailscaleIPv4(a.address)) {
        candidates.push({ name, address: a.address })
      }
    }
  }
  // Préférer l'interface nommée « Tailscale » si plusieurs adresses correspondent.
  return (candidates.find((c) => /tailscale/i.test(c.name)) ?? candidates[0])?.address
}

const host = findTailscaleAddress()
if (!host) {
  console.error(
    "Aucune adresse Tailscale (100.64.0.0/10) trouvée : lancez Tailscale et connectez-vous, puis réessayez.\n" +
      "Par sécurité, l'aperçu n'est jamais exposé sur le réseau local ni sur internet."
  )
  process.exit(1)
}

const server = await createServer({
  // `--demo` (npm run dev:remote:demo) : aperçu prérempli de données fictives.
  ...(process.argv.includes('--demo') ? { mode: 'demo' } : {}),
  server: {
    host,
    // Noms MagicDNS Tailscale (ex. mon-pc.tailnet.ts.net) ; l'IP est toujours acceptée.
    allowedHosts: ['.ts.net'],
  },
})
await server.listen()
server.printUrls()
console.log(`\nAperçu distant (mode mock, Tailscale uniquement) : http://${host}:${server.config.server.port}`)
