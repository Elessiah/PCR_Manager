#!/usr/bin/env bash
# ============================================================
# reset.sh -- Réinitialise les données locales de PCR Manager (macOS)
# ============================================================
# Usage : npm run reset:dev    (données du build de développement, PCRManager-dev)
#         npm run reset:prod   (données RÉELLES de l'app installée — irréversible)
#
# Supprime le dossier de données (base SQLCipher, clé enveloppée, documents joints),
# les données WebKit et le cache de l'application, et les secrets du Trousseau
# (clé DB, secret TOTP). En dev, le binaire non empaqueté peut ranger ses données WebKit
# sous un autre nom : l'app n'y stocke aucune donnée (pas de localStorage). La clé Secure Enclave n'est pas
# supprimée : l'application la réutilise à la prochaine activation.
# ============================================================
set -euo pipefail

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "Ce script est réservé à macOS." >&2
  exit 1
fi

mode="${1:-}"
case "$mode" in
  # Motif sur le chemin complet de l'exécutable : un reset dev ne ferme pas l'app installée.
  dev)  service="PCRManager-dev"; process="/debug/pcr-manager" ;;
  prod) service="PCRManager";     process="/PCR Manager.app/Contents/MacOS/" ;;
  *)    echo "Usage : $0 dev|prod" >&2; exit 1 ;;
esac

data_dir="$HOME/Library/Application Support/$service"
dirs=("$data_dir" "$HOME/Library/WebKit/$service" "$HOME/Library/Caches/$service")

echo "======================================"
echo "  PCR Manager -- Reset ($mode)"
echo "======================================"
echo "Dossiers : ${dirs[*]}"
echo "Trousseau: service « $service » (db_encryption_key, totp_secret)"
echo

if [[ "$mode" == "prod" ]]; then
  echo "ATTENTION : ceci efface DÉFINITIVEMENT les données réelles (travailleurs,"
  echo "suivi médical, dosimétrie, documents). Faites d'abord une sauvegarde chiffrée."
  # La confirmation doit venir d'une personne au clavier, jamais d'un pipe ou d'un script.
  if [[ ! -t 0 ]]; then
    echo "Reset prod refusé : à lancer depuis un terminal interactif." >&2
    exit 1
  fi
  read -r -p "Tapez EFFACER pour confirmer : " answer
  if [[ "$answer" != "EFFACER" ]]; then
    echo "Annulé."
    exit 1
  fi
fi

echo "[1/3] Fermeture de l'application..."
if pkill -f -- "$process" 2>/dev/null; then
  sleep 1
  echo "      Processus arrêté."
else
  echo "      Application non en cours d'exécution."
fi
# Ne jamais effacer une base encore ouverte : ses écritures suivantes seraient perdues.
# En prod on vérifie aussi les noms d'exécutable possibles, quel que soit le chemin d'installation.
still_running() {
  pgrep -f -- "$process" >/dev/null 2>&1 && return 0
  [[ "$mode" == "prod" ]] && { pgrep -x pcr-manager || pgrep -x "PCR Manager"; } >/dev/null 2>&1
}
if still_running; then
  echo "Un processus PCR Manager tourne encore (en prod, un build de dev ouvert compte aussi) :" >&2
  echo "fermez-le puis relancez le reset." >&2
  exit 1
fi

echo "[2/3] Suppression des dossiers de l'application..."
for dir in "${dirs[@]}"; do
  if [[ -d "$dir" ]]; then
    rm -rf -- "$dir"
    echo "      Supprimé : $dir"
  else
    echo "      Absent : $dir"
  fi
done

echo "[3/3] Suppression des secrets du Trousseau..."
for account in db_encryption_key totp_secret; do
  # Une suppression n'enlève qu'un élément : on boucle tant qu'il en reste.
  count=0
  while security delete-generic-password -s "$service" -a "$account" >/dev/null 2>&1; do
    count=$((count + 1))
  done
  if (( count > 0 )); then
    echo "      Supprimé : $account ($count)"
  else
    echo "      Absent : $account"
  fi
done

echo
echo "Reset terminé. Relancez l'application."
