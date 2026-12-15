# Saisie depuis le téléphone (lot P) — conception

> **Statut : conception seule (lot P0, 07/12/2026).** Aucun code produit n'existe encore. Ce document
> fixe l'architecture, le protocole, la cryptographie, le modèle de menace et le découpage en lots
> P1…P8. Les points marqués **« décision requise »** attendent l'arbitrage de l'utilisateur avant
> d'être codés.
>
> **À reprendre pour Windows avant toute reprise du lot P (mise à jour du lot W7, 16/12/2026).** Ce
> document a été écrit pour le Mac (macOS Catalina, trousseau, Secure Enclave, Bonjour, AirDrop,
> Safari 13). Le client tourne désormais sous **Windows 11** (lot W) et le code macOS est retiré :
> authentification par Windows Hello et / ou code TOTP avec la clé de la base liée au TPM
> (`auth_windows.rs`, `auth_totp.rs`, `protection_cle.rs`), plus de `security-framework`. Les
> sections propres au Mac (§ 3 à § 5 pour le nom `.local`, le pare-feu et le stockage des clés,
> § 12 « Compatibilité macOS Catalina ») sont à réécrire pour Windows ; le protocole (§ 5) et le
> modèle de menace restent la base. **Décision requise** à la reprise du lot P.

## 1. Besoin

Demande de l'utilisateur (07/12/2026) : remplir depuis le téléphone les formulaires comme les
évaluations et les validations internes, sans compte développeur Apple, en gardant les contraintes
de sécurité. Le téléphone n'est qu'un **outil de saisie** : il ne garde les données que le temps de
la saisie ; une fois poussées vers l'application Mac, elles ne sont plus conservées sur le téléphone.

Règle réseau écrite par l'utilisateur (07/12/2026, reprise dans `CLAUDE.md`) :

> « Nouvelle règle réseau : L'application ne doit en aucun cas utiliser le réseau pour récupérer des librairies, elle doit surtout pas envoyer des données sensibles et doit pouvoir fonctionner hors ligne. L'utilisation du réseau doit se limiter strictement à la communication avec des appareils vérifiés utilisant les applications du système PCR Manager, et doit limiter au maximum l'envoi de données tout de même. Le réseau peut aussi être utilisé pour l'authentification. »

Application à ce lot : le téléphone est un **appareil vérifié** (appairé et accepté sur le Mac, § 7.1) qui exécute une application du système PCR Manager (la PWA de ce dépôt, servie par le Mac) ; aucune bibliothèque n'est récupérée sur le réseau (§ 4.2) ; l'application Mac et la PWA restent utilisables hors ligne (la saisie téléphone est facultative, la coquille de la PWA est en cache) ; les envois sont réduits au strict minimum et abrégés (§ 6).

Décisions déjà prises (07/12/2026) :

| Sujet | Décision |
|-------|----------|
| Règle réseau | Voir la règle ci-dessus ; confirmation pour ce lot (« Oui, avec chiffrement ») : échange **local** Mac ↔ téléphone autorisé pour les saisies, **chiffré**, même Wi-Fi uniquement, serveur actif seulement quand l'application est ouverte et la base déverrouillée, rien de conservé sur le téléphone après l'envoi. |
| Qui lance une saisie | Le Mac **et** le téléphone, sur une connexion HTTPS sécurisée. |
| Liste envoyée au téléphone | Pour une saisie lancée depuis le téléphone : chaque travailleur sous la forme « 3 premières lettres du prénom + initiale du NOM » (« Keryan HOUSSIN » → « Ker. H. ») avec un identifiant opaque propre à la session (jamais l'id de la base, le NIR, une date ni une donnée médicale). |
| Reconnaissance du téléphone | Jeton d'appairage (QR scanné une fois, accepté sur le Mac, secret gardé par le téléphone, aucune donnée) ; le Mac liste et révoque les téléphones appairés. **Adresse MAC rejetée** (voir § 4.4). |
| Raspberry Pi | Ne sert que l'interface, aucune donnée ne passe par lui ; choix de l'hébergement laissé à la conception (voir § 3). |

## 2. Constat de départ (faits vérifiés dans le code, 07/12/2026)

- **Aucun serveur réseau n'existe aujourd'hui.** L'ancien protocole iPhone (`auth_iphone.rs`,
  `ecies.rs`, serveur HTTP local) a été supprimé par le commit `71aab32` (« remplace auth iPhone par
  TOTP ») ; l'authentification était alors `auth_mac.rs` (clé Secure Enclave du Mac) et
  `auth_totp.rs` (depuis le lot W7 : Windows Hello et / ou TOTP, `auth_windows.rs`,
  `auth_totp.rs` ; `auth_mac.rs` retiré). L'ancien protocole iPhone n'existe plus : rien n'est réutilisable tel quel, seulement des idées (QR, ECIES P-256). Le serveur de saisie
  est donc **entièrement nouveau**.
- `Cargo.toml` contenait alors `aes-gcm`, `hmac`, `rand`, `zeroize`, `security-framework` (Trousseau,
  Secure Enclave ; retiré au lot W7, la crate `windows` couvre le TPM et Windows Hello) ; il faudra ajouter un serveur TLS (proposé : `rustls` + un petit serveur HTTP
  bloquant, et `rcgen` pour générer les certificats ; `p256` + `hkdf` + `sha2` pour l'ECDH).
  Ce sont des crates Rust pures, sans appel réseau sortant. À vérifier en P1 : compilation et coût
  sur le Mac Catalina.
- Formulaires concernés par la première tranche :
  - **Évaluation** (lot F) : `src/lib/evaluationGrille.ts` (14 items, cotations A / E / N / NV),
    `src-tauri/src/commands/evaluation.rs` (`evaluation_create`, validation `valider_saisie`,
    brouillon possible, UNIQUE (travailleur, date)).
  - **Vérification technique interne — grille** (lot H) : `VtGrilleModal.tsx`,
    `src-tauri/src/commands/vt_interne.rs` (`vt_interne_grille_create`, 8 items C / NC / AR, tout
    obligatoire, pas de brouillon, liée à un **appareil**, pas à un travailleur).
  - « Validations internes » n'est pas un terme de l'application : interprété comme la **grille de
    vérification technique interne**. **Décision requise** : confirmer (ou s'agit-il des contrôles
    qualité internes, CQIp / CQIc ?).

## 3. Hébergement de la PWA : Mac ou Raspberry Pi

### Recommandation : le serveur local du Mac sert la PWA **et** l'API ; le Raspberry Pi n'est pas utilisé.

| Critère | Mac sert tout | Pi sert la PWA, Mac sert l'API |
|---------|---------------|--------------------------------|
| Certificat | Un seul certificat de confiance à installer (celui du Mac). | Le Pi peut avoir un certificat Let's Encrypt (domaine public + défi DNS-01), **mais** une page HTTPS ne peut appeler qu'une API HTTPS (le contenu mixte est bloqué) : le Mac doit **quand même** présenter un certificat reconnu par l'iPhone. Le Pi ne supprime donc pas l'installation du profil, il ajoute un second point de confiance. |
| Versions | La PWA livrée par le Mac correspond toujours à la version de l'application (grilles et validations changent avec les versions). | Risque de décalage PWA ↔ Mac à chaque version ; étape de déploiement manuelle sur le Pi. |
| Confiance | Un seul point : l'application installée sur le Mac. | Le code JavaScript qui manipule les saisies vient du Pi : un Pi compromis peut servir une page qui exfiltre les saisies vers un tiers, même si aucune donnée ne « passe » par lui. |
| Réseau | Aucun domaine public, aucun DNS externe. | Un nom de domaine public et une émission Let's Encrypt (appels Internet depuis le Pi), CORS à ouvrir sur le Mac. |
| Coût sur le Mac (Catalina, peu puissant) | Quelques fichiers statiques (quelques centaines de Ko), servis une fois puis mis en cache par le service worker : négligeable. | Nul côté statique, mais l'API TLS tourne de toute façon sur le Mac. |
| Coquille disponible Mac éteint | La coquille reste en cache sur le téléphone (service worker) et affiche « Mac non joignable ». | Idem ; aucun gain réel : sans Mac, aucune saisie n'est possible. |

Le seul avantage réel du Pi (un certificat public pour la coquille) disparaît dès que l'API du Mac
doit être appelée en HTTPS. La PWA est donc servie par le Mac.

### Port fixe (pas aléatoire)

Le stockage d'une PWA (clé d'appairage, service worker) est lié à son **origine**
(schéma + hôte + port). Un port aléatoire changerait l'origine à chaque lancement : appairage perdu
et icône d'écran d'accueil cassée. Port **fixe**, élevé, non privilégié (proposé : `47820`,
modifiable dans les réglages en cas de conflit ; le changer impose de réappairer).

### Nom d'hôte

- **Nom mDNS `<nom-du-mac>.local`** dans le certificat (SAN `dNSName`) : stable quand l'adresse IP
  change (DHCP). iOS résout les noms `.local` (Bonjour).
- Risque : certains Wi-Fi d'entreprise / d'hôpital **bloquent le multicast** (mDNS) ou **isolent les
  clients** (le téléphone ne peut alors joindre aucun poste du réseau). **Décision requise :** sur
  quel réseau la saisie sera-t-elle utilisée (box personnelle, Wi-Fi de l'établissement, partage de
  connexion) ? Un test réel est prévu en P1 avant tout autre lot.
- Repli si `.local` ne résout pas : SAN `iPAddress` avec l'adresse IP courante, certificat réémis
  quand l'IP change (§ 5.1, option B).

## 4. Architecture

```mermaid
flowchart LR
  subgraph Mac["Mac (Catalina) — application PCR Manager"]
    UI["Interface (WKWebView)"] -- IPC Tauri --> Core["Rust : commandes + validateurs"]
    Core --> DB[("SQLCipher")]
    Srv["Serveur de saisie TLS<br/>port fixe, réseau local, actif seulement<br/>si session ouverte + mode activé"] --> Core
  end
  subgraph Phone["iPhone — PWA écran d'accueil"]
    PWA["PWA mobile/ (coquille en cache)<br/>saisies en mémoire vive seulement"]
    IDB[("IndexedDB : clé d'appairage<br/>non extractible + clé publique du Mac")]
  end
  PWA -- "HTTPS (certificat local)<br/>+ chiffrement de bout en bout AES-GCM" --> Srv
  PWA --- IDB
```

### 4.1 Côté Mac (Rust)

- Nouveau module `src-tauri/src/saisie_mobile/` : `serveur.rs` (TLS, routes), `crypto.rs`
  (ECDH, HKDF, AES-GCM, séquences), `appairage.rs`, `sessions.rs`, `certificat.rs`.
- **Écoute uniquement** quand : la base est ouverte (`DbState.conn` = `Some`), la session est
  authentifiée (`SessionState.authenticated`) **et** l'utilisateur a activé « Saisie depuis le
  téléphone » pour cette session. Arrêt immédiat à la déconnexion, à la réinitialisation, à la
  fermeture et sur le **bouton d'arrêt** toujours visible.
- **Interface d'écoute** : l'adresse de l'interface du réseau local (jamais `0.0.0.0`, jamais une
  adresse publique) ; refus de toute connexion dont l'adresse source n'est pas dans le même
  sous-réseau privé (RFC 1918 / lien local). **IPv6** : Bonjour publie aussi les adresses IPv6 du
  Mac pour `<nom>.local` et iOS essaie souvent IPv6 d'abord ; soit le serveur écoute aussi sur
  l'adresse IPv6 lien local / ULA (`fe80::/10`, `fd00::/8`) de la même interface avec le même
  filtre de source, soit IPv4 seul (repli d'iOS, plus lent) : à trancher en P1. En IPv6, « même
  sous-réseau » veut dire : pour `fe80::/10`, même interface (identifiant de zone) ; pour une ULA,
  même préfixe `/64` que l'adresse du Mac ; jamais une adresse IPv6 globale. Le serveur écoute sur
  l'adresse **stable** de l'interface, pas sur les adresses temporaires (confidentialité IPv6), qui
  changent régulièrement. Si l'adresse de l'interface change (DHCP, autre Wi-Fi), le serveur
  ferme ses connexions et se relance sur la nouvelle adresse (jamais d'élargissement à
  `0.0.0.0`) ; ce redémarrage réseau n'est **pas** un « arrêt du serveur » au sens de § 5.3 : les
  `ref`, les demandes en attente et les appairages sont gardés.
- **TLS** : TLS 1.2 et 1.3 seulement (seules versions de `rustls`), suites AEAD.
- **Limites** (proposition) : 4 connexions simultanées, 1 téléphone en session à la fois,
  10 requêtes / s par adresse, corps limité à 64 Ko, délais de lecture / écriture de 10 s (lecture
  de la requête et écriture de la réponse ; une attente longue est tenue au plus 25 s, l'attente de
  l'acceptation d'un appairage au plus 2 min, puis réponse vide et nouvelle requête), 5 échecs
  d'authentification → adresse bloquée 5 min. Le pare-feu applicatif de macOS (s'il est activé)
  demandera d'autoriser les connexions entrantes de PCR Manager. Une connexion qui n'a pas encore
  ouvert de session chiffrée (§ 5.3) est fermée en premier quand la limite est atteinte (sinon
  quelques connexions lentes d'un tiers bloqueraient le vrai téléphone). Le blocage par adresse peut
  être déclenché par un tiers qui usurpe l'adresse du téléphone : c'est un déni de service accepté
  (bouton « Débloquer » sur le Mac), jamais une fuite.
- **En-têtes** (défense en profondeur contre le *DNS rebinding* et les appels d'autres sites) :
  l'en-tête `Host` doit valoir exactement `<nom>.local:47820` (ou l'IP du certificat en option B),
  l'en-tête `Origin` des requêtes `/api/*` exactement l'origine de la PWA ; sinon 421 / 403 sans
  détail. Comparaison après passage en minuscules ASCII (le nom local de macOS peut contenir des
  majuscules, les navigateurs écrivent l'hôte en minuscules) ; la valeur attendue vient du
  certificat du serveur, jamais de la requête. Toutes les routes `/api/*` sont en **`POST` seulement** (autre méthode → 405) et une
  requête `/api/*` sans `Origin` est refusée : les navigateurs n'ajoutent pas `Origin` à une requête
  `GET` / `HEAD` de même origine (MDN, *Origin*), une API en `GET` obligerait donc à accepter son
  absence et affaiblirait ce contrôle. Aucun cookie, aucune authentification ambiante (l'API n'accepte que des messages chiffrés
  avec la clé de session), aucun en-tête CORS (`Access-Control-Allow-*` jamais émis) ;
  `Cache-Control: no-store` et `X-Content-Type-Options: nosniff` sur toutes les réponses de l'API.
- **Indicateur** dans l'application : « Saisie téléphone active — iPhone de … » + « Arrêter ». Les
  demandes d'appairage s'affichent dans une fenêtre à accepter / refuser.
- **Aucune API de lecture** au-delà de : la liste abrégée (§ 6.1), la liste des appareils pour la
  grille VT (§ 6.2) ; le modèle de formulaire est embarqué dans la PWA. Les écritures passent par les
  **mêmes validateurs** que l'interface (`valider_saisie` de `evaluation.rs`, contrôles de
  `vt_interne.rs`) et par un garde équivalent à `ensure_authenticated` : session de saisie valide +
  session Mac authentifiée.
- **Journal** : `journal_acces` reçoit « appairage », « révocation », « saisie reçue du téléphone
  <nom> » ; jamais le contenu d'une saisie dans un journal texte, un message d'erreur ou un log.
  Le serveur n'écrit **rien** sur la sortie standard / d'erreur (ni corps de requête, ni `ref`, ni
  adresse IP, ni clé) ; les réponses d'erreur au téléphone sont des codes génériques
  (« session expirée », « saisie refusée : champ X invalide ») sans donnée de la base. Test en P2 :
  aucun `println!` / `eprintln!` / `log::` dans `saisie_mobile/`.
- **Clés côté Mac** (`M`, clé du certificat serveur, autorité en option B) : dans la **base
  SQLCipher** (table `saisie_mobile_cle`, chiffrée au repos, lisible seulement base ouverte, c'est-à-
  dire exactement quand le serveur peut tourner), **jamais** dans les sauvegardes, effacées par la
  réinitialisation du lot L (la base est effacée) et quand l'utilisateur désactive définitivement la
  saisie téléphone. **Pas** le Trousseau « cet appareil uniquement »
  (`kSecAttrAccessibleWhenUnlockedThisDeviceOnly`) prévu d'abord : cet attribut n'existe que dans le
  trousseau « protection des données », dont l'accès exige des droits de signature autorisés par un
  profil de provisionnement, donc un compte développeur Apple, exclu ; le trousseau fichier
  qu'utilise l'application l'ignore (Apple, TN3137). Voir § 12.
  « Jamais dans les sauvegardes » : la sauvegarde chiffrée (`export_import.rs`) liste ses tables
  une à une ; ces tables n'y sont pas ajoutées et un test Rust (P2) vérifie que le fichier exporté
  ne contient ni `saisie_mobile_cle`, ni `telephone_appaire`, ni `saisie_id_recu`, ni
  `saisie_recue`. Les sauvegardes Time Machine du Mac copient en revanche le fichier de la base
  (toujours chiffré par SQLCipher) : même risque que pour la base elle-même, à écrire dans
  `docs/security.md`. « Effacées » : suppression sous `PRAGMA secure_delete = ON` suivie de
  `PRAGMA wal_checkpoint(TRUNCATE)`, pour que la clé (surtout l'autorité de l'option B) ne reste
  pas dans une page libérée de la base ou dans le journal WAL.
- **Nom du téléphone** saisi à l'appairage : 40 caractères au plus, caractères de contrôle refusés,
  affiché comme texte (jamais interprété) ; il n'est utile qu'à l'utilisateur, ne pas y mettre de
  nom de personne (conseil affiché).

### 4.2 Côté téléphone (PWA dans ce dépôt)

- Nouveau dossier `mobile/` : application Vite + React séparée (`mobile/index.html`,
  `mobile/src/`), construite dans `dist-mobile/` et **embarquée dans les ressources Tauri** (servie
  par le serveur Rust, jamais depuis Internet).
- **Aucune bibliothèque récupérée sur le réseau** (règle réseau du 07/12/2026) : pas de CDN, pas
  d'import distant, pas de police ou d'icône en ligne ; tout (React, décodeur de QR, polices) est
  empaqueté au build dans `dist-mobile/`, servi par le Mac seul. CSP de la PWA envoyée en
  **en-tête HTTP** (une balise `<meta>` ne peut pas porter `frame-ancestors`) :
  `default-src 'self'; script-src 'self'; connect-src 'self'; img-src 'self' blob:;
  object-src 'none'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'` (aucune origine
  distante, aucun script en ligne ni `eval`, PWA impossible à encadrer par un autre site), gardée
  par un test comme `src/test/offline-assets.test.ts`.
- **Partage** avec `src/` : grilles et validateurs déplacés dans un dossier commun
  (`src/shared/` : `evaluationGrille.ts`, codes et libellés de la grille VT, formats JJ/MM/AAAA).
  Le Rust reste l'autorité (validation refaite côté Mac).
- **Cible navigateur** : `build.target` propre à `mobile/`, sans toucher la cible Safari 13 du
  bureau. **Décision requise : version d'iOS du téléphone** (Réglages › Général › Informations).
- **Aucune persistance des saisies** : ni `localStorage`, ni `sessionStorage`, ni IndexedDB, ni
  Cache API pour les données ; état en mémoire vive uniquement. Le service worker ne met en cache
  **que** les fichiers statiques de la coquille (liste fixe générée au build) et jamais une réponse de
  l'API (`/api/*` toujours réseau seul, `Cache-Control: no-store`). Il garde les réponses telles
  que reçues du Mac, **avec leurs en-têtes** (dont la CSP), et ne fabrique jamais de page HTML
  lui-même : une page servie depuis le cache sans l'en-tête CSP perdrait cette protection (test
  en P4).
- **Effacement** de l'état en mémoire à l'envoi réussi, à « Annuler », après 10 min d'inactivité,
  et après un passage en arrière-plan (`visibilitychange` → `hidden`) de plus de 60 s (proposition :
  un appel téléphonique court ne fait pas perdre la saisie). **Décision requise** : durée tolérée.
  Ces effacements **priment** sur l'attente de l'accusé (§ 5.3) : une saisie pas encore acceptée
  par le Mac (Mac injoignable, serveur arrêté) est effacée quand même, conformément à la règle
  « rien de conservé sur le téléphone ». La PWA l'annonce avant (« Saisie non envoyée — effacée
  dans N min », bouton « Renvoyer ») pour que la perte ne soit jamais silencieuse.
- Seul contenu persistant : en IndexedDB, la **clé privée d'appairage non extractible**
  (`CryptoKey`, `extractable: false`), la clé publique du Mac et l'identifiant d'appairage. Aucune
  donnée de travailleur, d'appareil ni de saisie.
- Interface en français, dates JJ/MM/AAAA, `autocomplete="off"`, `autocorrect="off"`,
  `autocapitalize="off"`, `spellcheck="false"` sur les champs libres (le clavier d'iOS apprend des
  mots tapés : ces attributs le limitent, sans garantie ; à vérifier en P4), aucune écriture dans le
  presse-papiers. Les champs libres sont réduits au minimum (intervenant de la grille VT).
- **Réalisme de l'effacement** : en JavaScript, « effacer » veut dire abandonner les références
  (état React remis à zéro, `CryptoKey` de session oubliée) ; le ramasse-miettes libère la mémoire
  plus tard et une chaîne ne peut pas être mise à zéro. C'est acceptable parce que la mémoire d'une
  application iOS n'est lisible par aucune autre application, mais ce n'est **pas** un effacement
  sûr : la documentation ne doit pas le présenter ainsi.
- **Capture du sélecteur d'applications** : iOS photographie l'écran au passage en arrière-plan et
  une page web n'a **aucune API** pour l'empêcher. La PWA masque le formulaire sur
  `visibilitychange` / `pagehide`, sans garantie que le masquage précède la capture (à mesurer en
  P5) ; la capture reste dans le stockage chiffré de l'iPhone.
- **Cache navigateur** : toutes les réponses de l'API en `no-store` ; la coquille (seule chose en
  cache) ne contient aucune donnée ; une PWA d'écran d'accueil n'a pas de bouton « Précédent ».
- **Clé `T`** : générée avec `extractable: false` et l'usage `deriveBits` seul ; WebKit permet de
  ranger un `CryptoKey` dans IndexedDB sans en exposer les octets (clonage structuré). Ce n'est
  **pas** le Secure Enclave : un attaquant qui exécute du code dans l'origine de la PWA peut
  **utiliser** la clé (pas la copier). Seul cas : code de la PWA remplacé (voir § 5.3, limites).

### 4.3 Contraintes iOS — faits vérifiés

- Web Crypto (`crypto.subtle`), service workers et `getUserMedia` (caméra pour le QR) exigent un
  **contexte sécurisé** (HTTPS) — MDN, *Features restricted to secure contexts*.
- Une application ajoutée à l'écran d'accueil a un **stockage séparé de Safari** (WebKit,
  bug 181849) : l'appairage doit donc se faire **dans la PWA installée**, pas dans un onglet Safari.
  Ordre imposé : installer le profil → ouvrir l'adresse dans Safari → « Sur l'écran d'accueil » →
  ouvrir la PWA → scanner le QR d'appairage avec la caméra **dans la PWA**.
- WebKit efface le stockage écrit par script après 7 jours d'utilisation de Safari sans interaction
  avec le site ; une application d'écran d'accueil a son **propre compteur**, remis à zéro à chaque
  utilisation, et WebKit ne s'attend pas à ce que ses données soient effacées (WebKit, *Full
  Third-Party Cookie Blocking and More*, 2020). Si la clé d'appairage disparaît malgré tout, il
  suffit de réappairer (aucune donnée perdue).

### 4.4 Pourquoi pas l'adresse MAC

- Une page web n'a **aucun accès** à l'adresse MAC du téléphone.
- iOS utilise par défaut une **adresse Wi-Fi privée** propre à chaque réseau et, depuis iOS 18, un
  mode « Rotatif » qui la change toutes les deux semaines (Apple, support.apple.com/102509).
- Une adresse MAC se falsifie trivialement sur le même réseau.

## 5. Cryptographie

### 5.1 Certificat TLS local

Exigences iOS (Apple, *Requirements for trusted certificates in iOS 13 and macOS 10.15*,
support.apple.com/103769) : clés RSA ≥ 2048 bits, signature SHA-2, nom **dans le SAN** (le CN n'est
plus lu), EKU `id-kp-serverAuth`, validité **≤ 825 jours**. La limite plus courte de 398 jours
(2020) ne s'applique pas aux autorités ajoutées par l'utilisateur ou l'administrateur (Apple,
*About upcoming limits on trusted certificates*, support.apple.com/102028).

Schéma proposé (généré par l'application sur le Mac de l'utilisateur, jamais dans le dépôt) :

1. Une **autorité locale** « PCR Manager — <nom du Mac> » (ECDSA P-256, `CA:true`, longueur de
   chaîne 0) est générée. Elle doit porter un **CN** et l'extension *Basic Constraints* : sans eux,
   iOS ne la propose pas dans *Réglages des certificats* (signalé sur les forums développeurs
   d'Apple, à confirmer en P1 ; des régressions de cet écran ont aussi été signalées sous iOS 18).
2. Elle signe un **certificat serveur** (ECDSA P-256, SAN `<nom>.local`, EKU serverAuth,
   validité 825 jours).
3. **Option A (recommandée)** : la clé privée de l'autorité est **détruite** aussitôt (`zeroize`,
   jamais écrite) : personne, pas même un voleur du Mac, ne peut ensuite fabriquer un autre
   certificat accepté par l'iPhone. Renouvellement (environ tous les 2 ans, ou changement de nom du
   Mac) = nouvelle autorité + nouveau profil à installer.
   En défense en profondeur, l'autorité de l'option A porte aussi *Name Constraints* limitée à
   `<nom>.local` si P1 montre qu'iOS l'accepte (sinon on s'en passe : la clé est détruite).
   **Option B (repli si `.local` ne fonctionne pas)** : clé de l'autorité gardée dans la **base
   SQLCipher** (§ 4.1), certificat serveur réémis avec l'IP courante quand elle change (l'origine
   de la PWA contient alors l'IP : une nouvelle IP = nouvelle origine, donc PWA à réinstaller et
   téléphone à réappairer, car le stockage est propre à chaque origine ; l'option B exige en
   pratique une adresse IPv4 réservée pour le Mac dans la box, à vérifier en P1) ; autorité limitée
   par l'extension *Name Constraints* aux plages privées (prise en charge par iOS **à vérifier en P1
   sur un vrai iPhone** — ne pas la supposer ; seul témoignage trouvé : un fil des forums Apple
   indiquant qu'iOS 9 l'appliquait strictement). **Décision requise si P1 montre qu'iOS ne
   l'applique pas** : l'option B laisserait alors sur le Mac une clé capable de faire accepter par
   l'iPhone un certificat pour **n'importe quel site** (un logiciel malveillant ou un voleur du Mac
   déverrouillé pourrait intercepter tout le HTTPS du téléphone) ; préférer alors renoncer à la
   saisie sur ce réseau.
4. Si le nom Bonjour du Mac change (renommage, conflit « nom-2.local »), le certificat ne correspond
   plus : l'application le détecte au démarrage du serveur et propose de refaire la préparation
   (nouveau profil, réappairage), sans jamais réémettre en silence.
5. La **clé privée du certificat serveur** est conservée dans la base SQLCipher (§ 4.1) ; jamais
   en clair sur disque. Le profil `.mobileconfig` (certificat public seul) est écrit dans un dossier
   temporaire **propre à l'utilisateur** (`$TMPDIR` de macOS ou dossier de l'application, droits
   `0700`, jamais `/tmp`, fichier créé en exclusif) le temps de l'envoi AirDrop, puis supprimé à la
   fin de l'envoi (réussite ou échec signalés par le service de partage), sinon au prochain
   démarrage. L'empreinte affichée au § 5.2 est calculée sur le certificat **en mémoire**, jamais
   relue dans ce fichier : un fichier remplacé entre l'écriture et l'envoi serait ainsi trahi par
   la comparaison d'empreinte.

**Risque à expliquer à l'utilisateur** : une autorité racine « pleinement approuvée » sur l'iPhone
peut, si sa clé fuit, intercepter n'importe quel site HTTPS consulté depuis ce téléphone. D'où
l'option A (clé détruite) et le retrait du profil quand la saisie n'est plus utilisée.

### 5.2 Installation du certificat sur l'iPhone (pas-à-pas utilisateur)

1. Sur le Mac : *Saisie depuis le téléphone › Préparer l'iPhone*. L'application affiche
   l'**empreinte SHA-256** de l'autorité.
2. Transfert du profil (`.mobileconfig` contenant **uniquement** le certificat public de
   l'autorité, aucune donnée) : **par AirDrop seulement** depuis le Mac (liaison directe
   Mac ↔ iPhone, hors du Wi-Fi partagé, sans Internet ; l'utilisateur choisit son propre iPhone).
   **Aucun port HTTP en clair n'est ouvert.** Raison (revue de sécurité du 07/12/2026, finding
   majeur) : un fichier servi en clair sur le Wi-Fi peut être remplacé par n'importe quel poste du
   réseau ; si l'utilisateur saute la comparaison de l'étape 4 (64 caractères hexadécimaux), il
   approuve totalement **l'autorité de l'attaquant** : celui-ci peut alors intercepter tout le HTTPS
   du téléphone (banque, messagerie) et servir une fausse PWA qui lit les saisies en clair ; le
   chiffrement de bout en bout n'y peut rien, puisque son code viendrait de l'attaquant. Un appareil
   pas encore vérifié n'a pas non plus à recevoir quoi que ce soit par le réseau (règle réseau du
   07/12/2026). **Décision requise** si AirDrop est indisponible (iPhone géré, AirDrop désactivé) :
   autoriser un repli par téléchargement en clair (risque ci-dessus, comparaison d'empreinte
   obligatoire) ou renoncer à la saisie sur ce téléphone.
3. Sur l'iPhone : *Réglages › Général › VPN et gestion de l'appareil* (« Profils » sur les
   anciennes versions d'iOS) › profil téléchargé › *Installer* (code de l'iPhone demandé).
4. Avant d'activer la confiance : ouvrir les détails du certificat du profil et comparer
   l'empreinte SHA-256 avec celle du Mac, affichée par groupes de 4 caractères ; comparer **au
   moins** les 16 premiers et les 16 derniers caractères (fabriquer un certificat qui coïncide sur
   ces 128 bits est hors de portée). Différente → ne pas continuer, supprimer le profil. Même avec
   AirDrop, cette étape protège contre un profil reçu d'un autre appareil.
5. *Réglages › Général › Informations › Réglages des certificats* → activer « PCR Manager — … » sous
   « Activer la confiance totale pour les certificats racines ». Un profil installé à la main n'est
   **pas** approuvé pour TLS tant que cette étape n'est pas faite (Apple, *Trust manually installed
   certificate profiles*, support.apple.com/102390).
6. Ouvrir `https://<nom>.local:47820` dans Safari → *Partager › Sur l'écran d'accueil* → ouvrir
   l'icône → appairage (§ 7.1).

### 5.3 Chiffrement de bout en bout (en plus de TLS)

Ce paragraphe décrit la partie classique ; le protocole implémenté sera la **version 2**, qui y
ajoute l'échange hybride ML-KEM-768 du § 5.4 (post-quantique).

TLS protège le transport ; une seconde couche applicative **authentifie les deux appareils**
(le téléphone appairé et le Mac épinglé), protège contre le rejeu et rend inutile une simple
connexion au port. **Limite à ne pas cacher** : le code de la PWA est lui-même livré par TLS ; si
la confiance TLS est trompée (autorité d'un attaquant approuvée, téléphone géré par un MDM qui
installe un proxy), l'attaquant peut servir un code modifié qui lit les saisies **avant** le
chiffrement. La seconde couche ne remplace donc pas la vérification de l'autorité (§ 5.2) : elle
protège contre un tiers qui n'a **pas** de certificat accepté (faux serveur, mDNS empoisonné,
écoute), et sert de preuve d'identité du téléphone pour le Mac.

- Primitives Web Crypto retenues : **ECDH P-256**, **HKDF-SHA-256**, **AES-256-GCM**, plus
  **ML-KEM-768** en hybride (§ 5.4 : Web Crypto ou bibliothèque embarquée) (X25519 n'est
  arrivé que tardivement dans Safari : non retenu ; versions exactes à vérifier sur la table de
  compatibilité MDN une fois la version d'iOS connue, et en P1 sur le téléphone).
- **Clés longues** : Mac `M` (P-256, privée dans la base SQLCipher, publique dans le QR
  d'appairage) ;
  téléphone `T` (P-256 générée dans la PWA, `extractable: false`, publique envoyée à l'appairage).
  `id_appairage` = 128 bits aléatoires (jamais l'id de la table), envoyé en clair dans TLS à
  l'ouverture de session pour que le Mac retrouve `T_pub`.
- **Clé de session** : à chaque ouverture, le téléphone génère une clé éphémère `t`, le Mac une clé
  éphémère `m` (secret de session persistant après coup : la fuite ultérieure de `T` ou `M` ne
  déchiffre pas une session passée) ;
  `IKM = ECDH(T, M) ‖ ECDH(t, m)` (Web Crypto : `deriveBits`, concaténés puis importés comme clé
  HKDF), `sel = nonce_tel ‖ nonce_mac` (2 × 128 bits aléatoires),
  `transcript = SHA-256("PCRManager-saisie-v1" ‖ id_appairage ‖ T_pub ‖ M_pub ‖ t_pub ‖ m_pub)` (version 2 : étiquette `"PCRManager-saisie-v2"`, `ss_pq` ajouté à `IKM`, `ek_t` et `ct`
  ajoutés au transcript, § 5.4)
  (champs de longueur fixe : `id_appairage` 16 octets, clés publiques non compressées de
  65 octets, donc concaténation sans ambiguïté) ;
  deux clés AES-256-GCM distinctes, `info = transcript ‖ "tel->mac"` et `info = transcript ‖
  "mac->tel"` (lier les clés publiques éphémères et statiques au calcul évite qu'un tiers les
  échange sans être détecté).
- **Confirmation de clé** : la réponse du Mac à l'ouverture contient un premier message chiffré
  (`seq = 0`, sens mac→tel, contenu fixe + `id_session`) ; le téléphone n'envoie **aucune** donnée
  tant qu'il ne l'a pas déchiffré. Un faux serveur est ainsi détecté avant le moindre envoi.
  Dans l'autre sens, le Mac ne connaît le téléphone qu'au premier message `tel->mac` valide :
  jusque-là la session est **à demi ouverte** (n'importe qui connaissant un `id_appairage` peut en
  créer une) ; elle ne compte pas pour « 1 téléphone en session », ne remplace pas une session
  confirmée du même téléphone et est détruite après 10 s sans message valide. Pour cela, le
  téléphone envoie aussitôt après la confirmation de clé un premier message `tel->mac` (`seq = 0`,
  contenu fixe), avant toute attente longue. Une nouvelle session du même téléphone ne remplace
  l'ancienne qu'une fois confirmée.
  La clé publique `M` vient **du QR** (jamais du réseau) : un faux serveur qui se ferait passer pour
  le Mac (IP usurpée, mDNS empoisonné) ne peut pas calculer `ECDH(T, M)` → échec. C'est
  l'**épinglage** du Mac, indépendant du certificat TLS.
- **Messages** : `{ seq, ciphertext }` ; `seq` entier strictement croissant par sens et par session,
  inclus dans les données associées (AAD) avec l'id de session, le sens et le **type de message**
  (route : liste, saisie, attente…), pour qu'un message chiffré ne puisse pas être rejoué sur une
  autre route ; IV de 96 bits = `seq` sur 96 bits (clé propre à chaque sens, donc jamais deux fois
  le même IV avec la même clé), étiquette GCM de 128 bits ; session close avant 2³² messages.
  Le récepteur refuse tout `seq` ≤
  dernier accepté → **protection contre le rejeu et le réordonnancement**. Conséquence : le
  téléphone **sérialise** ses requêtes (une seule en vol : l'attente longue est annulée avant un
  envoi de saisie), sinon une requête plus ancienne arrivée en retard serait refusée ; un refus de
  `seq` ferme la session et le téléphone en rouvre une (la saisie reste en mémoire).
- **Demande lancée par le Mac** (§ 7.2) : si l'attente longue est annulée ou coupée, la réponse qui
  portait la demande peut être perdue. Le Mac garde donc la demande en attente tant que le
  téléphone ne l'a pas confirmée (chaque requête du téléphone porte le dernier `seq` mac→tel
  déchiffré **dans la session courante**, les `seq` repartant de 0 à chaque session) et la renvoie
  dans la réponse suivante, sous un nouveau `seq`, y compris dans une session rouverte : une
  confirmation reçue dans une session ne vaut jamais pour un `seq` d'une autre.
- **Durée de vie des `ref`** (§ 6) : la correspondance `ref` → id est liée au **téléphone appairé
  et à l'exécution du serveur**, pas à la session chiffrée : une session rouverte (refus de `seq`,
  coupure Wi-Fi, 15 min sans message) garde les mêmes `ref`, sinon la saisie restée en mémoire ne
  pourrait plus être rattachée ; le redémarrage sur changement d'adresse (§ 4.1) ne la détruit
  pas non plus. Elle est détruite à l'arrêt du serveur, à la déconnexion du Mac et
  à la révocation du téléphone ; l'ordre des suffixes de collision (« Ker. H. (1) ») est fixé pour
  la même durée. `ref` inconnue (serveur relancé entre-temps) → refus « travailleur à choisir de
  nouveau » : le téléphone garde les cotations, l'utilisateur rechoisit dans la nouvelle liste, et
  le Mac affiche le nom complet à la validation (§ 6.3). Jamais de rattachement automatique par
  libellé.
- **Envoi idempotent** : chaque saisie porte un `id_saisie` aléatoire de 128 bits, contrôlé
  **avant** la résolution de `ref` ; un `id_saisie` déjà reçu renvoie **le même accusé** (pas une
  erreur), même dans une nouvelle session et après un redémarrage du Mac. Les `id_saisie` reçus sont
  gardés 30 jours dans une **table dédiée** (`saisie_id_recu` : `id_saisie`, date de réception,
  rien d'autre), **pas** dans `saisie_recue` dont la ligne est supprimée à la validation (§ 6.3) :
  sinon un renvoi après validation recréerait la saisie. Le téléphone n'efface une saisie envoyée
  **qu'à réception de l'accusé** : un accusé perdu (coupure Wi-Fi) ne fait ni perdre la saisie ni
  créer un doublon (sous réserve des effacements de § 4.2, qui priment).
- **Durée** : session close après 15 min sans message, à l'arrêt du serveur et à la déconnexion du
  Mac ; clés de session effacées (`zeroize` côté Rust, références abandonnées côté PWA).

### 5.4 Post-quantique : échange de clés hybride (version 2 du protocole)

Règle du 07/12/2026 (`CLAUDE.md`) et lot Q ([security.md](./security.md#post-quantique-lot-q-07122026)) :
une saisie enregistrée aujourd'hui sur le Wi-Fi ne doit pas pouvoir être déchiffrée plus tard par
un ordinateur quantique. L'ECDH P-256 du § 5.3 seul ne le garantit pas. **Conception seulement**,
à prouver en P2/P3 ; rien n'est implémenté.

- **Version du protocole** : la version 1 (§ 5.3, ECDH seul) **n'est jamais déployée**. Le seul
  protocole implémenté est la **version 2** : chaque ouverture de session porte `v = 2` en clair
  (dans TLS) ; le Mac refuse toute autre valeur (« mettez à jour l'application »), sans repli vers
  le classique seul. Une version future (3…) se négociera de la même façon, l'ancienne n'étant
  acceptée que si elle reste hybride.
- **Primitives** : celles du § 5.3 **plus ML-KEM-768** (FIPS 203). Jamais ML-KEM seul : le
  secret de session dépend toujours des deux échanges (classique **et** post-quantique) ; casser
  l'un ne suffit pas.
- **Échange (un aller-retour, comme au § 5.3)** :
  1. à l'ouverture, le téléphone génère en plus une paire ML-KEM-768 **éphémère** `(dk_t, ek_t)` et
     envoie `ek_t` (1 184 octets) avec `t_pub` et `nonce_tel` ;
  2. le Mac encapsule vers `ek_t` : `(ct, ss_pq) = ML-KEM.Encaps(ek_t)` et renvoie `ct`
     (1 088 octets) avec `m_pub` et `nonce_mac` ;
  3. le téléphone décapsule `ss_pq = ML-KEM.Decaps(dk_t, ct)` puis efface `dk_t`.
  `IKM = ECDH(T, M) ‖ ECDH(t, m) ‖ ss_pq` (32 + 32 + 32 octets) ;
  `transcript = SHA-256("PCRManager-saisie-v2" ‖ id_appairage ‖ T_pub ‖ M_pub ‖ t_pub ‖ m_pub ‖
  ek_t ‖ ct)` (toutes les longueurs sont fixes, concaténation sans ambiguïté) ; dérivation HKDF et
  clés par sens inchangées (§ 5.3). Lier `ek_t` et `ct` au transcript empêche un tiers de les
  remplacer sans être détecté.
- **Authentification** : reste classique (`ECDH(T, M)`, clé `M` épinglée par le QR, confirmation
  de clé du § 5.3). Elle n'a besoin de tenir que **pendant** la session : un attaquant actif devrait
  déjà disposer d'un ordinateur quantique au moment de l'échange. La menace « collecter maintenant,
  déchiffrer plus tard » est passive : la partie ML-KEM éphémère y répond, avec un secret de
  session persistant après coup (`dk_t` effacé).
- **Taille et coût** : environ 2,3 Ko de plus par ouverture de session ; une génération de clé, une
  encapsulation et une décapsulation ML-KEM par session. Coût sur le Mac Catalina et sur l'iPhone
  à mesurer en P2 (attendu faible, **à prouver**).
- **Implémentations** (aucune bibliothèque chargée par le réseau) :
  - **Mac (Rust)** : crate ML-KEM embarquée, maintenue, de préférence en Rust pur, testée avec les
    vecteurs officiels FIPS 203, MSRV compatible avec la CI, compilation pour macOS 10.15 et
    `cargo audit` propres. Choix de la crate : **à vérifier en P2/P3**.
  - **Téléphone (PWA)** : prise en charge de ML-KEM par le Web Crypto de Safari sur l'iPhone
    (iOS 27) : **à vérifier en P2/P3** (ne pas la supposer). À défaut, bibliothèque JavaScript
    embarquée dans la coquille servie par le Mac (maintenue, vecteurs FIPS 203 en tests,
    `dk_t` jamais persistée). Le choix de la bibliothèque et son audit sont **à vérifier en P2/P3**.
  - L'outil de diagnostic (P1) pourra tester la présence de ML-KEM dans le Web Crypto du téléphone
    comme il teste déjà ECDH et HKDF (sans donnée).
- **Clé longue `M` du Mac** : reste P-256 (authentification). Une clé longue ML-KEM n'est pas
  nécessaire pour la confidentialité (l'éphémère suffit) ; ML-DSA pour l'authentification est de
  priorité moindre (une signature ou une authentification ne se casse pas après coup).
- **TLS** : `rustls` 0.23 propose les groupes hybrides `X25519MLKEM768` et `SECP256R1MLKEM768`
  uniquement avec le fournisseur `aws-lc-rs` (vérifié dans les sources 0.23.48 ; le fournisseur
  `ring` de l'outil P1 n'en a aucun). À vérifier en P2/P3 : compilation de `aws-lc-rs` pour
  macOS 10.15 (code C, cible minimale), MSRV, `cargo audit`, et prise en charge de ces groupes par
  Safari sur l'iPhone (groupe négocié journalisable par l'outil de diagnostic, sans donnée). TLS
  hybride ne remplace pas le chiffrement de bout en bout hybride : les deux sont prévus.
- **Certificats** : restent ECDSA P-256 / SHA-256 (exigences d'iOS, § 5.1) ; un certificat
  post-quantique ou hybride accepté par iOS est **à vérifier**, et n'est pas prioritaire (pas de
  déchiffrement après coup).

## 6. Minimisation des données (tranche 1)

### 6.1 Évaluation

| Sens | Champ | Forme | Remarque |
|------|-------|-------|----------|
| Mac → tél. | travailleur | `{ ref: "r_8f3a…", label: "Ker. H." }` | `ref` = 128 bits aléatoires, correspondance gardée **en mémoire du Mac**, détruite en fin de session de saisie (arrêt du serveur, déconnexion, révocation : la « session » de la décision du 07/12/2026, pas la session chiffrée de § 5.3) ; jamais l'id de la base. |
| Mac → tél. | date proposée | date du jour | Aucune date du travailleur. |
| Mac → tél. | grille | **rien** | Les 14 items sont dans la PWA (code partagé) ; seul le code de grille est vérifié. |
| tél. → Mac | `ref`, `date_evaluation` (ISO), `cotations` (14 × code → A / E / N / NV), `brouillon` | quelques centaines d'octets | Ni nom, ni fonction, ni NIR. |

Jamais envoyé : NIR, date de naissance, fonction, n° de dosimètre, évaluations précédentes, statut
d'habilitation, historique.

« Ker. H. » est une donnée **pseudonymisée, pas anonyme** : dans une petite équipe elle désigne une
personne, et avec les cotations elle forme une donnée personnelle (résultat d'évaluation). Elle
reste donc protégée comme le reste (TLS + chiffrement de bout en bout, jamais stockée sur le
téléphone) ; l'abréviation limite seulement ce qu'un regard sur l'écran ou un téléphone volé en
cours de session peut révéler.

**Abréviation** : 3 premières lettres du prénom (« Jean-Pierre » → « Jea. ») + initiale du NOM
(« DE LA FONTAINE » → « D. ») ; prénom de moins de 3 lettres gardé tel quel.
**Collisions** (deux « Ker. H. ») — proposition : suffixe neutre « Ker. H. (1) » / « Ker. H. (2) »
dans un ordre tiré au hasard à chaque session (ne révèle rien), et **le Mac affiche le nom complet à
la validation** avec possibilité de réattribuer la saisie au bon travailleur. Variantes : ajouter la
fonction abrégée, ou allonger le prénom jusqu'à lever l'ambiguïté (révèle davantage).
**Décision requise.**

Saisie lancée **depuis le Mac** : la liste n'est pas envoyée ; seul le travailleur choisi sur le Mac
part, sous la même forme `{ ref, label }`.

### 6.2 Vérification technique interne (grille)

| Sens | Champ | Forme | Remarque |
|------|-------|-------|----------|
| Mac → tél. | appareil | `{ ref, label }` (désignation + 4 derniers caractères du n° de série, proposé) | Donnée d'établissement, pas personnelle ; **décision requise** sur le libellé. |
| Mac → tél. | pré-remplissage | salle, détecteur (marque, type, numéro, date d'étalonnage), réglages (distance, kV, mA, mode) de la dernière VT interne | Comme `VtGrilleModal` ; aucune donnée de travailleur. |
| tél. → Mac | `ref`, date, intervenant, salle, détecteur, réglages, 4 doses (µSv/h), 8 items C / NC / AR | quelques centaines d'octets | Intervenant saisi sur le téléphone (texte libre, 200 caractères au plus). |

### 6.3 Réception sur le Mac

Proposition : toute saisie reçue va dans une **boîte « Saisies reçues »** (table `saisie_recue` dans
la base SQLCipher : chiffrée au repos, jamais un fichier) ; l'utilisateur l'ouvre dans le formulaire
existant pré-rempli (`EvaluationForm`, `VtGrilleModal`), vérifie, puis enregistre par la commande
habituelle ; la ligne reçue est alors supprimée. Aucun enregistrement définitif sans action sur le
Mac. Alternative : enregistrement direct (en brouillon pour une évaluation). **Décision requise :
validation obligatoire sur le Mac ou enregistrement direct.** Les saisies reçues ne sont jamais
exportées dans les sauvegardes (proposé), pas plus que `saisie_id_recu` ni la table des
téléphones appairés `telephone_appaire` (la clé `M` n'est jamais sauvegardée : restaurés
sur un autre Mac, ces appairages ne serviraient à rien et laisseraient croire à un téléphone
reconnu) ; conséquence à afficher, une saisie reçue mais pas encore
validée est perdue si le Mac est perdu ou réinitialisé avant validation ; l'application affiche le
nombre de saisies en attente (tableau de bord, et avertissement avant une sauvegarde ou une
réinitialisation). Une saisie reçue est contrôlée par les validateurs Rust **à la réception**
(refus immédiat, jamais stockée invalide) puis **de nouveau** à l'enregistrement définitif.

## 7. Flux

### 7.1 Appairage (une fois par téléphone)

```mermaid
sequenceDiagram
  participant U as Utilisateur
  participant M as Mac (PCR Manager)
  participant P as PWA (iPhone)
  U->>M: Saisie depuis le téléphone › Appairer un téléphone
  M->>M: code d'appairage C (128 bits, 5 min, usage unique)
  M-->>U: QR { hôte, port, clé publique M, C }
  U->>P: Ouvre la PWA, scanne le QR (caméra dans la PWA)
  P->>P: génère T (non extractible), vérifie l'origine
  P->>M: POST /api/appairage { T_pub, nom saisi, HMAC(C, T_pub ‖ M_pub) }
  M->>M: vérifie HMAC, C non expiré, non utilisé
  M-->>U: « Accepter iPhone de … ? » + code de vérification à 6 chiffres
  P-->>U: même code à 6 chiffres (dérivé de T_pub ‖ M_pub ‖ C)
  U->>M: Accepter (codes identiques)
  M->>M: enregistre { id, nom, T_pub, date } en base, journal
  M-->>P: { id_appairage } (chiffré)
  P->>P: garde T, M_pub, id_appairage (IndexedDB) — aucune donnée
```

Le code `C` et la clé `M_pub` ne transitent **que** par le QR (écran → caméra), jamais par le
réseau. Révocation : liste des téléphones appairés sur le Mac (nom, date, dernière utilisation) ;
« Révoquer » supprime `T_pub` **et ferme immédiatement** toute session ouverte par ce téléphone
(clés de session effacées, attente longue coupée) : le téléphone ne peut plus rien envoyer.

Précisions :

- « Vérifie l'origine » : la PWA compare `location.origin` à `https://<hôte>:<port>` du QR et
  refuse sinon. L'empreinte du certificat **ne figure pas** dans le QR : aucune API JavaScript ne
  donne accès au certificat TLS, la PWA ne pourrait pas la vérifier.
- La réponse `{ id_appairage }` est chiffrée avec une clé
  `HKDF-SHA256(IKM = ECDH(T, M), sel = C, info = "PCRManager-appairage-v1" ‖ T_pub ‖ M_pub)` : seul
  le téléphone qui détient `T` la lit, et la déchiffrer prouve que le serveur détient `M`. Cette clé
  ne chiffre qu'**un seul** message (`C` est à usage unique) : IV aléatoire de 96 bits joint au
  message, AAD = `"appairage"`.
- `C` est consommé par la **première** requête valide : une seconde requête avec le même `C`
  (QR photographié, regard par-dessus l'épaule) annule l'appairage en cours et affiche une alerte
  sur le Mac ; le code de vérification à 6 chiffres permet de voir qu'un autre appareil a répondu.
- Le Mac n'enregistre rien tant que l'utilisateur n'a pas accepté ; refus ou délai de 2 min →
  rien n'est gardé.

### 7.2 Saisie lancée depuis le Mac

```mermaid
sequenceDiagram
  participant M as Mac
  participant P as PWA
  P->>M: ouverture de session (ECDH éphémère, § 5.3)
  P->>M: attente (long polling chiffré, PWA au premier plan)
  M->>M: l'utilisateur choisit « Saisir sur le téléphone » pour un travailleur
  M-->>P: { type: evaluation, ref, label: "Ker. H.", date du jour }
  P->>P: saisie en mémoire vive
  P->>M: { id_saisie, ref, date, cotations, brouillon } (seq n)
  M->>M: validateurs Rust → « Saisies reçues »
  M-->>P: accusé { id_saisie }
  P->>P: efface l'état, revient à l'attente
```

La PWA doit être **ouverte au premier plan** : iOS suspend les pages en arrière-plan, et une
notification push exigerait un service de push en ligne (exclu).

### 7.3 Saisie lancée depuis le téléphone

```mermaid
sequenceDiagram
  participant P as PWA
  participant M as Mac
  P->>M: ouverture de session
  P->>M: demande de liste (évaluation)
  M-->>P: [{ ref, "Ker. H. (1)" }, { ref, "Ker. H. (2)" }, { ref, "Mar. D." }]
  P->>P: choix, saisie en mémoire
  P->>M: { id_saisie, ref, … }
  M->>M: validateurs → « Saisies reçues » (nom complet affiché pour vérification)
  M-->>P: accusé ; P efface la liste et la saisie
```

Proposition : la liste n'est envoyée que si l'utilisateur l'a autorisé sur le Mac pour la session
en cours (« Autoriser le téléphone à choisir le travailleur ») ; sinon seules les saisies lancées
depuis le Mac sont possibles. **Décision requise.**

## 8. Modèle de menace

| Menace | Scénario | Protection |
|--------|----------|-----------|
| Attaquant sur le même Wi-Fi (écoute) | Capture du trafic | TLS + chiffrement de bout en bout ; contenu minimal et abrégé. |
| Attaquant sur le même Wi-Fi (actif) | Se connecte au port du Mac, tente d'appairer | Appairage impossible sans le code `C` du QR + acceptation sur le Mac + code de vérification ; limites de débit ; serveur éteint par défaut. |
| Faux serveur « Mac » | Usurpation d'IP / de réponse mDNS, point d'accès pirate | Certificat d'une autorité locale dont la clé est détruite (option A) + clé `M_pub` épinglée depuis le QR : sans `M`, aucune clé de session. |
| Rejeu / réordonnancement | Renvoi d'une saisie capturée | `seq` strictement croissant dans l'AAD, sessions éphémères, `id_saisie` refusé une seconde fois. |
| Sessions à demi ouvertes | Un tiers qui connaît un `id_appairage` ouvre des sessions pour occuper la place du vrai téléphone | Session comptée seulement après le premier message `tel->mac` valide, détruite après 10 s sinon (§ 5.3). |
| Saisie rattachée au mauvais travailleur | Session rouverte, `ref` perdue, nouvel ordre des suffixes « (1) » / « (2) » | `ref` stables pendant l'exécution du serveur, jamais de rattachement par libellé, nom complet affiché sur le Mac (§ 5.3, § 6.3). |
| Téléphone volé / déverrouillé | Accès à la PWA | Aucune donnée stockée (seulement la clé d'appairage) ; aucune session si le Mac n'a pas activé la saisie ; révocation depuis le Mac (ferme la session en cours) ; liste abrégée seulement si autorisée ; les saisies envoyées passent par la boîte « Saisies reçues » (si la décision 5 la retient), ce qui bloque une saisie fabriquée. |
| Autorité d'un attaquant approuvée sur le téléphone | Profil substitué à l'installation, ou téléphone géré (MDM) avec proxy d'entreprise | Profil par AirDrop seulement + comparaison d'empreinte (§ 5.2). **Non couvert** par le chiffrement de bout en bout (le code de la PWA viendrait de l'attaquant). Téléphone géré par un MDM tiers : déconseillé pour la saisie (à écrire dans la documentation utilisateur). |
| QR d'appairage photographié | Un tiers scanne le QR avant le vrai téléphone | `C` à usage unique, seconde tentative = alerte et annulation, code de vérification à 6 chiffres, acceptation sur le Mac. |
| Code de la PWA modifié | Mise à jour malveillante de la coquille | La coquille ne vient que du Mac (ressources embarquées dans l'application signée) ; un tiers sans certificat accepté ne peut pas la remplacer (le service worker ne s'installe qu'en HTTPS valide). |
| *DNS rebinding* / site tiers | Une page d'un autre site appelle `https://<nom>.local:47820` | Certificat valable seulement pour `<nom>.local` ; contrôle strict de `Host` et `Origin` ; aucun cookie ni en-tête CORS ; API utilisable seulement avec la clé de session. |
| Page malveillante sur le téléphone | Autre site qui appelle l'API | Origine différente → aucun accès au stockage de la PWA ; CORS fermé ; l'API exige la clé de session ; clé `T` non extractible. |
| Clé d'appairage perdue / effacée | iOS efface le stockage, téléphone réinitialisé | Réappairage ; ancienne entrée révoquée sur le Mac. |
| Fuite de la clé de l'autorité | Interception de tout HTTPS du téléphone | Option A : clé détruite après signature ; option B : base SQLCipher + contrainte de noms. Profil à retirer quand la saisie n'est plus utilisée. |
| Raspberry Pi compromis | (s'il était utilisé) page piégée qui exfiltre les saisies | Pi **non utilisé** (§ 3). |
| Bibliothèque piégée chargée en ligne | CDN compromis qui injecte du code dans la PWA | Aucune ressource distante : tout est embarqué et servi par le Mac, CSP `'self'` (règle réseau du 07/12/2026). |
| Déni de service | Saturation du port, connexions lentes, blocage d'adresse usurpée | Limites de connexions, de débit et de taille ; connexions sans session fermées en premier ; bouton d'arrêt et « Débloquer » ; le reste de l'application n'en dépend pas (fil séparé). |
| Données laissées sur le téléphone | Cache, capture du sélecteur d'applications, apprentissage du clavier | Aucun stockage, `no-store`, service worker sans cache d'API ; contenu masqué sur `visibilitychange` (sans garantie, § 4.2) ; correction automatique désactivée sur les champs libres. Effacement mémoire = abandon des références, pas un effacement sûr (§ 4.2). |
| Fuite par les journaux | Corps de requête ou `ref` écrits dans un log | Aucune sortie console du serveur, erreurs génériques, journal `journal_acces` sans contenu (§ 4.1). |
| Mac compromis | — | Hors périmètre (le Mac détient déjà toutes les données). |

## 9. Inventaire des formulaires

| Formulaire | Fichier | Tranche | Remarque |
|------------|---------|---------|----------|
| Évaluation des compétences | `EvaluationForm.tsx` | **1** | Travailleur, grille fixe. |
| Vérification technique interne (grille) | `VtGrilleModal.tsx` | **1** | Appareil (« validations internes », à confirmer). |
| Élément AR « Marquer comme fait » | `ArFaitModal.tsx` | 2 | Appareil. |
| Réalisation d'un contrôle qualité interne / externe | `AppareilModals.tsx` | 2 | Rapport PDF : pièce jointe depuis le téléphone, **décision requise**. |
| Vérification technique externe (date + PDF) | `AppareilModals.tsx` | 2 | Idem PDF. |
| Panne, maintenance préventive | `MaintenanceModals.tsx` | 2 | Texte libre + PDF facultatif. |
| Formation à un appareil (date) | `SaisieDateFormation.tsx` | 2 | Travailleur + appareil. |
| Habilitation : formation RP travailleurs / patients, dosimétrie | `HabilitationTab.tsx` | 3 | Dates seulement. |
| Visite médicale | `HabilitationTab.tsx` | **exclu (proposé)** | Donnée de santé : **décision requise**. |
| Fiche travailleur (NIR, naissance…) | `TravailleurFiche.tsx`, `TravailleursList.tsx` | **exclu** | Identifiants personnels : jamais sur le téléphone. |
| Appareil, établissement, délais, premier démarrage, réinitialisation, conflits d'import | divers | **exclu** | Administration : Mac uniquement. |

## 10. Découpage en lots

Chaque lot est autonome et relu seul (pipeline habituel : impl, revues UI / données / sécurité).

- **P1 · Preuve sur le réseau réel** : petit serveur TLS Rust derrière un réglage caché, autorité
  locale + certificat `.local`, page sans donnée ; vérifier sur le Mac Catalina et l'iPhone réel :
  résolution `.local`, installation et confiance du profil, contexte sécurisé, service worker,
  Web Crypto P-256 / HKDF / AES-GCM, `CryptoKey` non extractible dans IndexedDB d'une PWA d'écran
  d'accueil, caméra dans la PWA, autorité visible dans *Réglages des certificats* (CN, *Basic
  Constraints*), *Name Constraints*, transfert du profil par AirDrop depuis le Mac Catalina.
  Décide option A / B.
  Outil et guide de test : `outils/diagnostic-telephone/`, `docs/saisie-telephone-diagnostic.md`.
- **P2 · Serveur de saisie Mac** : démarrage / arrêt liés à la session, interface locale, port
  fixe, limites, bouton d'arrêt, indicateur, clés dans la base SQLCipher ; tests Rust (arrêt à la
  déconnexion, refus hors sous-réseau, limites).
- **P3 · Appairage et chiffrement** : table `telephone_appaire` (migration), QR, code de
  vérification, acceptation, liste / révocation, journal ; chiffrement de bout en bout et séquences
  (vecteurs de test communs Rust ↔ TypeScript).
- **P4 · PWA coquille** : dossier `mobile/`, build séparé embarqué dans Tauri, service worker
  statique, installation sur l'écran d'accueil, scan du QR ; tests garantissant l'absence de stockage
  des saisies (`localStorage`, IndexedDB hors clé, Cache API).
- **P5 · Évaluation depuis le téléphone** : code partagé `src/shared/`, liste abrégée et collisions,
  saisie lancée par le Mac et par le téléphone, boîte « Saisies reçues », effacement mémoire.
- **P6 · Grille VT interne depuis le téléphone** : liste des appareils, pré-remplissage, envoi,
  réception.
- **P7 · Documentation utilisateur et sécurité** : pas-à-pas d'installation et de retrait du
  profil ; `docs/security.md` aligné sur le protocole réel.
- **P8 · Tranches 2 et 3** (AR fait, CQ, VT externe, pannes, préventives, formation appareil, puis
  habilitation) selon les décisions.

## 11. Décisions requises

> **Arbitrages de l'utilisateur du 07/12/2026** (prévalent sur les propositions ci-dessous) :
> n° 1 = grille VT interne ; n° 2 = iPhone 12 Pro, iOS 27.2.1, tenu à jour sur la dernière version
> d'iOS ; n° 3 = Wi-Fi de l'établissement, sinon partage de connexion de l'iPhone ;
> n° 4, 5, 6, 7, 10, 11, 14 = propositions acceptées ; n° 12 = AirDrop, sinon installation du profil
> par le partage de connexion de l'iPhone avec le Mac seul connecté et empreinte comparée en entier
> (écran guidé), jamais par téléchargement sur un réseau partagé. Restent ouverts : n° 8, 9, 13.

1. « Validations internes » = grille de vérification technique interne, ou contrôles qualité
   internes ?
2. Version d'iOS du téléphone (cible de build de `mobile/`).
3. Réseau d'utilisation (box, Wi-Fi de l'établissement avec isolation des clients ?, partage de
   connexion) — conditionne `.local` et la faisabilité.
4. Collisions d'abréviation : suffixe neutre + correction sur le Mac (proposé), fonction abrégée,
   ou prénom allongé ?
5. Saisie reçue : validation obligatoire sur le Mac (proposé) ou enregistrement direct ?
6. Liste abrégée envoyée au téléphone : toujours, ou seulement après autorisation par session sur le
   Mac (proposé) ?
7. Durée tolérée en arrière-plan sur le téléphone avant effacement (proposé : 60 s).
8. Libellé d'un appareil envoyé au téléphone.
9. Pièces jointes PDF depuis le téléphone (tranche 2) : exclues ou autorisées ?
10. Visite médicale : exclue du téléphone (proposé) ?
11. Un seul téléphone en session à la fois (proposé) ou plusieurs ?
12. Si AirDrop est indisponible : repli par téléchargement du profil en clair (risque : autorité
    d'un attaquant approuvée si l'empreinte n'est pas comparée, § 5.2) ou pas de saisie sur ce
    téléphone ?
13. Si P1 montre qu'iOS n'applique pas *Name Constraints* : option B (clé d'autorité gardée sur le
    Mac, capable de signer pour n'importe quel site) acceptée, ou pas de saisie sur ce réseau
    (§ 5.1) ?
14. Clés de la saisie téléphone côté Mac : base SQLCipher (proposé : effacées avec la base, une
    seule protection à gérer) ou élément du trousseau fichier, rendu possible sans demande répétée
    par la signature auto-signée (§ 12) ?

## 12. Compatibilité macOS Catalina

Le Mac de l'utilisateur est sous **macOS Catalina 10.15** (Intel, puisque les Mac Apple Silicon
démarrent au moins sous Big Sur) et peu puissant. Vérification de toute la conception
(07/12/2026) :

| Élément | Catalina 10.15 | Source / à vérifier |
|---------|----------------|---------------------|
| Tauri 2 | Cible minimale par défaut d'un bundle Tauri : macOS 10.13 ; l'application tourne déjà sous Catalina depuis la 1.6.0 (lot K, binaire universel dont la partie `x86_64` sert ici). | Tauri, *Configuration* (`bundle.macOS.minimumSystemVersion`) ; contrôles sur le vrai Mac du lot K6. |
| Crates du serveur (`rustls`, `rcgen`, `p256`, `hkdf`, `sha2`, `qrcode`) | Rust pur (ou avec `ring` / `aws-lc-rs` pour la cryptographie de `rustls` et `rcgen`) : aucun appel à une API système récente. La cible Rust `x86_64-apple-darwin` vise macOS 10.12 au minimum. Pas de nouvel environnement asynchrone : `tokio` est déjà présent avec Tauri ; un serveur à quelques fils bloquants suffit. | Rust, *Platform Support* ; en P1, vérifier que le binaire ne lie aucun symbole plus récent (`otool -l`, `LC_BUILD_VERSION` ≤ 10.15) et le lancer sur le Mac Catalina. |
| Stockage des clés | **Corrigé (bloquant)** : le trousseau « protection des données » (attribut « cet appareil uniquement ») exige des droits autorisés par un profil de provisionnement, donc un compte développeur Apple (exclu). Clés `M`, serveur et autorité (option B) dans la base SQLCipher (§ 4.1). **Signature auto-signée** (décision du 05/12/2026, `docs/build-deploy.md`) : elle ne change pas cette conclusion. Le droit `keychain-access-groups` est *restreint* : il doit être autorisé par un profil de provisionnement, que seul le site Apple Developer crée et signe ; un certificat auto-signé ne peut pas en obtenir. Elle rend en revanche **stable** d'une version à l'autre l'exigence désignée de l'application, donc la liste d'accès (ACL) d'un élément du trousseau *fichier* (sans demande après mise à jour) : ranger ces clés dans un élément du trousseau fichier (sans « cet appareil uniquement », protégé par le mot de passe de session et l'ACL) serait une alternative valable, de force comparable (la clé de la base y est déjà), mais séparée du cycle de vie de la base (réinitialisation, désactivation) et ouverte à toute application signée avec le même certificat. **Décision requise** (14, recommandation : base SQLCipher). | Apple, TN3137 ; TN3125 *Inside Code Signing: Provisioning Profiles* (droits restreints, profils signés par le site Apple Developer). |
| Génération de l'autorité et des certificats, export du profil | Faits en Rust (`rcgen`, `.mobileconfig` = fichier plist écrit par l'application) : aucune API Security.framework (ni `SecCertificate`, ni trousseau) n'est nécessaire. Destruction de la clé de l'autorité : vérifier en P1 que le type de clé de `rcgen` peut être effacé (`zeroize`) ou ne la tenir que dans un tampon qu'on efface. | `rcgen` ; P1. |
| Envoi du profil par AirDrop | AirDrop Mac ↔ iPhone existe depuis OS X Yosemite / iOS 8. Le guide de l'iPhone ne cite que le courriel et la page web comme sources d'un profil : la réception d'un `.mobileconfig` par AirDrop est d'usage courant mais **non documentée par Apple**, à vérifier en P1 depuis le Catalina. Envoi depuis l'application par le service de partage AirDrop de macOS (`NSSharingService`, présent sous 10.15), sinon « Afficher dans le Finder » puis *Partager › AirDrop*. Sur l'iPhone, un profil non installé sous 8 min est supprimé, et la *Protection en cas de vol de l'appareil* doit être désactivée pour l'installer hors d'un lieu familier. | Apple 102418 (Continuité), 102400 (installer un profil). Si P1 échoue : décision 12. |
| Nom `.local` | Bonjour publie `<nom local>.local` sous Catalina (*Préférences Système › Partage*, « Nom d'hôte local ») : aucune bibliothèque mDNS à ajouter ; le nom est lu par l'application (`SCDynamicStoreCopyLocalHostName`). Par défaut ce nom contient souvent le prénom de l'utilisateur du Mac (« Prenom-MacBook ») : il est déjà diffusé par Bonjour, mais il apparaît aussi dans le certificat, le profil et le nom de l'autorité ; l'écran de préparation le montre et conseille un nom neutre **avant** de créer l'autorité (un renommage ultérieur impose de refaire la préparation, § 5.1). | P1 (réseau réel, décision 3). |
| Demande d'accès au réseau local | La protection « Réseau local » de macOS n'existe qu'à partir de macOS 15 Sequoia : aucune demande sous Catalina. | Eclectic Light, *How local network privacy could affect you* (2026). |
| Pare-feu applicatif | S'il est activé, macOS demande d'autoriser les connexions entrantes de PCR Manager (application non signée par une autorité) ; tant que l'alerte n'a pas de réponse, les connexions sont refusées. Avec « Bloquer toutes les connexions entrantes », la saisie est impossible : l'application l'explique sans proposer de modifier le pare-feu. Signature ad hoc changeant à chaque version : la demande peut revenir après une mise à jour. | Apple, *Bloquer les connexions avec un pare-feu* (mh34041) ; P1. |
| App Nap et veille | Une application masquée peut être ralentie par App Nap (réponses tardives à l'attente longue). Pendant que le serveur est actif, l'application déclare une activité (`NSProcessInfo.beginActivity`, présent depuis 10.9) ; la mise en veille du Mac coupe la saisie (le téléphone affiche « Mac non joignable ») : empêcher la veille n'est **pas** proposé. | P2 (mesure). |
| Interface Mac ajoutée (préparation de l'iPhone, QR, empreinte, fenêtre d'acceptation, boîte « Saisies reçues », indicateur et bouton d'arrêt) | Soumise aux règles Safari 13 / 13.1 de `CLAUDE.md` : composants de fenêtre existants (pas de `<dialog>`), pas de `gap` flex écrit à la main, pas de `replaceAll` / `BigInt` / `randomUUID` côté interface (l'aléa vient de Rust). Le QR est calculé en **Rust** (`qrcode`) et dessiné en `<svg>` par React, pour ne pas ajouter de bibliothèque JavaScript de QR (`BigInt` fréquent). Gardé à l'époque par `src/test/safari13-compat.test.ts`, retiré au lot W4 (client sous Windows 11, WebView2) : à revoir à la reprise du lot P. | `CLAUDE.md` ; P2 / P5. |
| Post-quantique (§ 5.4) | macOS Catalina ne fournit aucun algorithme post-quantique (TLS du système, CryptoKit, Web Crypto de Safari 13) : ML-KEM-768 et TLS hybride viennent de crates Rust embarquées (le serveur TLS est `rustls`, indépendant du TLS du système). Compilation de la crate ML-KEM et de `aws-lc-rs` pour macOS 10.15 et coût sur le Mac : **à vérifier en P2/P3**. | `rustls` 0.23.48 (sources) ; P2/P3. |
| Coût processeur | Une poignée de main TLS ECDSA P-256 et un ECDH par session, AES-GCM (accéléré par AES-NI sur Intel) sur quelques centaines d'octets, attente longue au repos : coût négligeable, sans fil actif en dehors des requêtes. Seuls coûts notables : la génération des clés (une fois) et l'envoi de la coquille (quelques centaines de Ko, une fois). Mesure prévue en P1 sur le Mac Catalina. | P1. |

Seul point bloquant trouvé : le stockage des clés dans le trousseau « cet appareil uniquement »
(corrigé ci-dessus). Points non garantis sous Catalina, à prouver en P1 avant tout autre lot :
AirDrop d'un `.mobileconfig`, résolution `.local` sur le réseau réel, pare-feu.

## Références

- MDN — *Features restricted to secure contexts* :
  https://developer.mozilla.org/en-US/docs/Web/Security/Secure_Contexts/features_restricted_to_secure_contexts
- MDN — `SubtleCrypto.deriveKey()` (compatibilité ECDH / HKDF) :
  https://developer.mozilla.org/en-US/docs/Web/API/SubtleCrypto/deriveKey
- Apple — *Trust manually installed certificate profiles in iPhone and iPad* :
  https://support.apple.com/102390
- Apple — *Requirements for trusted certificates in iOS 13 and macOS 10.15* :
  https://support.apple.com/103769
- Apple — *About upcoming limits on trusted certificates* (398 jours, sauf autorités ajoutées par
  l'utilisateur) : https://support.apple.com/102028
- MDN — en-tête `Origin` (absent des `GET` / `HEAD` de même origine) :
  https://developer.mozilla.org/en-US/docs/Web/HTTP/Reference/Headers/Origin
- Apple — *Use private Wi-Fi addresses on iPhone* : https://support.apple.com/102509
- WebKit — *Full Third-Party Cookie Blocking and More* (plafond de 7 jours, applications d'écran
  d'accueil) : https://webkit.org/blog/10218/full-third-party-cookie-blocking-and-more/
- WebKit Bugzilla 181849 — stockage des applications d'écran d'accueil séparé de Safari :
  https://bugs.webkit.org/show_bug.cgi?id=181849
- Apple Developer Forums — autorité privée absente des *Réglages des certificats* (CN, *Basic
  Constraints*, *Name Constraints* sous iOS 9) : https://developer.apple.com/forums/thread/89568 ;
  régression iOS 18 : https://developer.apple.com/forums/thread/764673
- Apple — TN3137 *On Mac keychain APIs and implementations* (trousseau fichier et trousseau
  « protection des données », droits autorisés par un profil de provisionnement) :
  https://developer.apple.com/documentation/technotes/tn3137-on-mac-keychains
- Apple — *Install a configuration profile on your iPhone* (8 min, Protection en cas de vol) :
  https://support.apple.com/102400
- Apple — *Continuity features and requirements* (AirDrop : OS X Yosemite, iOS 8) :
  https://support.apple.com/102418
- Apple — *Block connections to your Mac with a firewall* :
  https://support.apple.com/guide/mac-help/mh34041
- Tauri — *Configuration* (`bundle.macOS.minimumSystemVersion`, 10.13 par défaut) :
  https://tauri.app/reference/config/
- Rust — *Platform Support* (`x86_64-apple-darwin`, macOS 10.12+) :
  https://doc.rust-lang.org/rustc/platform-support.html
- Apple — TN3125 *Inside Code Signing: Provisioning Profiles* (droits restreints, dont
  `keychain-access-groups`, autorisés seulement par un profil signé par Apple) :
  https://developer.apple.com/documentation/technotes/tn3125-inside-code-signing-provisioning-profiles
- Eclectic Light — *How local network privacy could affect you* (macOS 15 et suivants) :
  https://eclecticlight.co/2026/01/14/how-local-network-privacy-could-affect-you/
- MDN — `SubtleCrypto.deriveBits()` : https://developer.mozilla.org/en-US/docs/Web/API/SubtleCrypto/deriveBits
