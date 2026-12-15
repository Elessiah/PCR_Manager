# Architecture

## Vue d'ensemble

PCR Manager est une application de gestion réglementaire basée sur Tauri 2, un framework desktop natif. Le frontend React 18 (TypeScript, Vite) s'exécute dans une webview et communique avec un backend Rust via des commandes IPC. Les données résident en SQLite local (chiffré SQLCipher), sans aucune connexion réseau. L'authentification utilise le standard WebAuthn (Passkey). Le déploiement produit un exécutable natif optimisé pour Windows, macOS et Linux.

## Diagramme

```text
┌──────────────────────┐    ┌──────────────────────┐    ┌──────────────────────┐
│ React 18 + TS        │    │ Tauri Core (Rust)    │    │ SQLite + SQLCipher   │
│ Vite, Router, RQ     │◄──►│ commands/ + auth.rs  │◄──►│ pcr.db (AppData)     │
│ src/                 │IPC │ src-tauri/src/       │    │ __migrations table   │
└──────────────────────┘    └──────────────────────┘    └──────────────────────┘
```

## Couches et responsabilités

| Couche | Localisation | Rôle |
|--------|--------------|------|
| Primitives UI | `src/components/ui/` | Boutons, badges, tableaux, formulaires réutilisables. |
| Layout | `src/components/layout/` | AppShell contenant navigation, sidebar, topbar. |
| Modules métier | `src/modules/<domaine>/` | Pages par domaine : Dashboard, Établissement, TravailleursList/Fiche, AppareilsList/Fiche, Actions. |
| Lib pure (frontend) | `src/lib/` | api.ts (wrapper IPC), utilitaires (status, habilitation, cn). |
| Types partagés | `src/types/domain.ts` | Interfaces TypeScript (Établissement, Travailleur, Appareil, Document, etc.). |
| Commandes Tauri | `src-tauri/src/commands/` | Modules : établissement, travailleur, habilitation, formation, évaluation, appareil, vérification, contrôle qualité, document. |
| Auth | `src-tauri/src/auth_windows.rs`, `auth_totp.rs`, `protection_cle.rs` | Windows Hello et code TOTP, clé de la base enveloppée par le TPM (lot W2), session et verrouillage. |
| DB | `src-tauri/src/db.rs` | Ouverture SQLCipher (clé lue dans `keychain.rs`), migrations (`schema.sql`, `PRAGMA user_version`), `DbState` (`Mutex<Option<Connection>>`). |
| Modèles Rust | `src-tauri/src/models.rs` | Structs `Serialize`/`Deserialize` Serde alignées aux types TS. |

## Flow d'une requête type — charger la liste des travailleurs

1. **UI (React)** : Le composant `TravailleursList.tsx` utilise TanStack React Query via `useQuery(['travailleurs'])`.
2. **QueryFn** : La fonction appelle `api.travailleur.list()` depuis `src/lib/api.ts`.
3. **Wrapper TS** : La méthode `invoke<Travailleur[]>('travailleur_list')` sérialise le message pour Tauri.
4. **Tauri IPC** : Le routeur Tauri achemine l'appel vers la commande Rust `travailleur_list` (registrée dans `lib.rs`).
5. **Commande Rust** : `commands::travailleur::travailleur_list()` reçoit `state: tauri::State<DbState>`, verrouille le `Mutex` (parking_lot), exécute la requête SQL et mappe les lignes en structs `Travailleur`.
6. **Sérialisation** : Le résultat `Result<Vec<Travailleur>, String>` est sérialisé JSON par Tauri.
7. **Cache RQ** : React Query cache le résultat et déclenche le ré-rendu du composant.

L'API Tauri expose également des commandes pour établissement, appareil, vérification technique, contrôle qualité, document, sauvegardes chiffrées, connexion (Windows Hello, TOTP) et réinitialisation.

## Patterns et technologies clés

**Frontend** :
- React Router pour le routage SPA (récupère le segment d'URL pour la page active).
- TanStack React Query pour la mise en cache côté client et la gestion de l'état asynchrone.
- Tailwind CSS pour le styling utility-first.
- Vite pour le build/dev rapide.

**Backend** :
- Tauri Builder avec setup hook : états `DbState`, `SessionState` et `Keychain` (aucune lecture de secret au démarrage), durcissement WebView2 (lot W5).
- Parking_lot `Mutex<Option<Connection>>` (base fermée tant qu'aucune connexion n'a déverrouillé la clé), lu par `state.get()`.
- `rusqlite` pour les requêtes SQL typées avec paramètres.
- Crate `windows` pour le TPM (CNG), Windows Hello, le Gestionnaire d'identifiants et les DACL.
- Serde pour la sérialisation/désérialisation JSON des structures.

## Bornes du système

- **Aucune connexion réseau** : toutes les données sont locales (SQLCipher), aucun port ouvert.
- **Déploiement monolithique** : installeur NSIS (.exe) pour Windows 11, WebView2 embarquée.
- **Single-user** : une instance par utilisateur ; pas de synchronisation multi-instance.
- **Versionning DB** : migrations numérotées dans `db.rs`, version dans `PRAGMA user_version`.
- **Répertoire données** : `%LOCALAPPDATA%\PCRManager\pcr.db` (dossier local à DACL privée).

## Démarrage et initialisation

À chaque lancement de l'application :
1. Tauri charge le main.rs qui appelle `pcr_manager_lib::run()` (lib.rs).
2. Le setup hook enregistre `DbState` (base fermée), `SessionState` et `Keychain`, pose la DACL privée du dossier et crée la fenêtre WebView2 durcie.
3. L'écran de démarrage appelle `startup_open_db` : sans méthode de connexion (premier lancement), la base est créée ou ouverte et migrée ; sinon elle reste fermée.
4. L'écran de connexion propose Windows Hello et / ou le code TOTP (`methodes_connexion`) ; la connexion déverrouille la clé (TPM), ouvre la base (`open_and_migrate`) et la session.
5. La webview React charge et initialise React Query, Router et l'état global.

## Liens

- [database.md](./database.md) — schéma SQL, tables, vues, migrations.
- [backend.md](./backend.md) — détails commandes Rust, modèles Serde, interactions DB.
- [frontend.md](./frontend.md) — composants, modules métier, patterns React/TypeScript.
