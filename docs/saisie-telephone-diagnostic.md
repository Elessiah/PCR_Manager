# Diagnostic de la saisie depuis le téléphone (lot P1) — guide de test

> **But** : vérifier sur **votre** Mac (Catalina) et **votre** iPhone, sur le **vrai** réseau,
> ce que la conception (`docs/saisie-telephone.md`) ne peut pas garantir sur le papier : nom
> `.local`, installation et confiance du profil, HTTPS avec l'autorité locale, service worker,
> Web Crypto, caméra et clé rangée dans l'application d'écran d'accueil, *Name Constraints*
> (décision 13 : option A ou B), AirDrop d'un profil depuis Catalina, partage de connexion,
> pare-feu, isolation des clients sur le Wi-Fi de l'établissement.
>
> **Aucune donnée** n'intervient : le diagnostic est un **programme séparé** de PCR Manager. Il
> n'ouvre ni la base, ni le Trousseau, ni le dossier de l'application, et ne touche pas à
> l'application installée.

## 1. Ce que fait le programme

- Il crée à chaque lancement **trois autorités de test** jetables (une sans contrainte, une
  limitée à votre Mac, une limitée à un nom qui n'existe pas). Chacune signe un seul certificat
  pour `<nom-du-mac>.local`, puis sa clé est abandonnée : elle n'est jamais écrite sur disque.
- Il écrit un profil (`.mobileconfig`, certificats **publics** seulement) dans un dossier privé
  du Mac, effacé à la fin du diagnostic. Une fois installé sur l'iPhone, ce profil est **supprimé
  automatiquement par iOS au bout de 24 heures** (avec la confiance dans ses autorités), même si
  l'étape « Fin du test » est oubliée. Chaque lancement crée de nouvelles autorités : un profil ne
  sert qu'au lancement qui l'a créé.
- Il ouvre trois ports HTTPS (`47820`, `47821`, `47822`) **seulement** sur l'adresse du réseau
  local (jamais sur Internet) et seulement après votre appui sur Entrée. Il refuse les appareils
  hors du réseau local, vérifie les en-têtes `Host` et `Origin`, et **s'arrête tout seul au bout
  de 60 minutes**. La commande `q` ferme tout et efface le profil.
- Le port HTTP `47823` (profil par le partage de connexion) ne s'ouvre que sur demande (`h`),
  seulement si le Mac est connecté au partage de connexion d'un iPhone, pour **un seul** envoi et
  5 minutes au plus, et seulement à l'iPhone qui partage sa connexion (`172.20.10.1`) : tout autre
  appareil est refusé et signalé. Jamais sur le Wi-Fi de l'établissement (décision 12).
- La page affichée sur l'iPhone fait les tests et montre un **code de résultat** (lettres et
  chiffres, aucune donnée). Ce code est aussi envoyé au Mac, et nulle part ailleurs.
- Seule chose gardée sur l'iPhone : une clé de test sans valeur (pour vérifier qu'elle survit à
  la fermeture de l'application), effacée par le bouton « Effacer les clés de test ».

**Pourquoi un programme séparé** plutôt qu'un mode caché dans PCR Manager : pour l'essayer, il
aurait fallu installer sur votre Mac une version non publiée de l'application, à côté de vos
vraies données (et une version non signée change l'autorisation du Trousseau). Le programme
séparé ne peut pas, par construction, lire vos données. L'alerte du pare-feu sera donc demandée
au nom du programme de test ; celle de PCR Manager viendra au lot P2.

## 2. Récupérer le programme

> **Depuis le lot W4 (15/12/2026)**, la CI ne construit plus le binaire macOS (CI macOS retirée, client macOS abandonné) : elle ne lance plus que clippy et les tests de l'outil sous Linux. La marche ci-dessous ne vaut que pour les anciennes exécutions de la CI ; le lot P (en pause) redéfinira la distribution sous Windows.

1. Sur GitHub : onglet **Actions** › exécution « CI » de la demande de fusion (ou de `main`) qui
   contient le lot P1 › en bas, **Artifacts** › `pcr-diagnostic-telephone-macos`.
2. Le fichier téléchargé contient `pcr-diagnostic-telephone-macos.tar.gz` et `SHA256SUMS.txt`.
   Dans le **Terminal** (Applications › Utilitaires), placez-vous dans le dossier du
   téléchargement (`cd ~/Downloads/pcr-diagnostic-telephone-macos`), puis :
   ```
   shasum -a 256 -c SHA256SUMS.txt
   tar -xzf pcr-diagnostic-telephone-macos.tar.gz
   ./pcr-diagnostic-telephone/pcr-diagnostic-telephone
   ```
   La première commande doit afficher `OK`.
3. Le programme n'est pas signé par Apple : macOS peut refuser de l'ouvrir. Dans ce cas :
   *Préférences Système › Sécurité et confidentialité › Général* › « Autoriser quand même »,
   puis relancez la dernière commande.
4. Si le pare-feu de macOS est activé, une alerte demande d'autoriser les connexions entrantes
   pour `pcr-diagnostic-telephone` : répondez **Autoriser** et notez qu'elle est apparue.

## 3. Partie A — Wi-Fi de l'établissement (installation du profil par AirDrop)

Le Mac et l'iPhone sont connectés au **Wi-Fi de l'établissement**.

1. **Version d'iOS** : sur l'iPhone, *Réglages › Général › Informations* : notez « Version
   d'iOS » et le modèle. Attendu (décision 2 du 07/12/2026) : **iPhone 12 Pro, iOS 27.2.1** ou
   plus récent (le téléphone est tenu à jour) ; notez toute différence.
2. Lancez le programme. Il affiche la version de macOS, le **nom local** du Mac, les adresses
   d'écoute et l'état du pare-feu. Si le nom contient un prénom, tapez `q`, changez-le dans
   *Préférences Système › Partage › Modifier…*, puis relancez. Appuyez sur **Entrée**.
3. Le programme affiche les **trois empreintes SHA-256** (une par autorité). Laissez la fenêtre
   ouverte.
4. **AirDrop** : tapez `f` puis Entrée. Le Finder montre le fichier
   `PCR-Manager-diagnostic.mobileconfig` : clic droit › *Partager* › *AirDrop* › votre iPhone.
   Sur l'iPhone, acceptez. Notez si le profil est bien reçu (« Profil téléchargé »).
   - Si l'iPhone refuse ou n'apparaît pas : notez-le et passez à la partie B (partage de
     connexion). **Ne téléchargez jamais le profil sur le Wi-Fi de l'établissement.**
   - Un profil non installé dans les 8 minutes est supprimé par iOS. La *Protection en cas de
     vol de l'appareil* peut bloquer l'installation hors d'un lieu familier.
5. **Installation** : *Réglages › Général › VPN et gestion de l'appareil* › « PCR Manager —
   diagnostic saisie téléphone » › *Installer* (code de l'iPhone).
6. **Empreintes** : dans le profil, *Plus de détails*, touchez chaque certificat : la rubrique
   des empreintes (SHA-256) doit être **identique en entier** à celle affichée par le Mac. Si une
   seule diffère : ne continuez pas, supprimez le profil et signalez-le. Si l'empreinte n'est pas
   affichée par iOS, notez-le.
7. **Confiance** : *Réglages › Général › Informations › Réglages des certificats* : activez la
   confiance totale pour les **trois** autorités « PCR Manager diagnostic 1 / 2 / 3 ». Notez
   combien apparaissent (une autorité absente de cet écran est une information importante).
8. **Safari** : ouvrez `https://<nom-du-mac>.local:47820` (adresse affichée par le Mac).
   - La page « Diagnostic saisie téléphone » s'affiche : très bien.
   - Sinon, essayez l'adresse IP affichée par le Mac (`https://192.168.x.x:47820`) et notez le
     résultat. Regardez aussi le Terminal : une ligne « Connexion … » prouve que l'iPhone atteint
     le Mac ; aucune ligne = réseau qui isole les appareils, ou pare-feu.
9. **Écran d'accueil** : dans Safari, *Partager* › *Sur l'écran d'accueil*, puis ouvrez
   **l'icône** « PCR diag ». Les tests se lancent seuls (une quinzaine de secondes).
10. **Caméra** : touchez « Tester la caméra » et autorisez. L'image s'affiche brièvement.
11. **Code A1** : recopiez le code affiché **sur l'iPhone**. Il apparaît aussi dans le Terminal
    (plus facile à copier), mais n'utilisez cette copie que si son `ID=…` est exactement celui
    affiché sur l'iPhone : un autre appareil du réseau pourrait envoyer un faux code au Mac.
12. **Clé après fermeture** : fermez l'application (balayez-la vers le haut dans le sélecteur
    d'applications), rouvrez l'icône : le code doit contenir `IDBP=1` (le bouton « Relancer
    les tests » sans fermer l'application donne `IDBP=-` : ce n'est pas une preuve). Recopiez-le
    (**code A2**).
13. **Contrôle visuel des contraintes** : dans Safari (pas l'icône), ouvrez
    `https://<nom-du-mac>.local:47822`. Notez si Safari affiche une page d'erreur (« Cette
    connexion n'est pas privée » ou équivalent) ou le texte « Connexion sécurisée réussie ».
14. **Hors ligne** : sur le Mac, tapez `r` (affiche le code du Mac), recopiez le **code Mac A**,
    puis `q`. Rouvrez l'icône sur l'iPhone : la page doit s'afficher quand même avec `HL=1`.
    Recopiez ce code (**code A3**).

## 4. Partie B — Partage de connexion de l'iPhone

À faire si AirDrop a échoué, et dans tous les cas pour vérifier le réseau de repli (décision 3).

1. Sur l'iPhone : supprimez le profil de la partie A (*VPN et gestion de l'appareil* › profil ›
   *Supprimer le profil*) ; gardez l'icône « PCR diag ».
2. Activez le **partage de connexion** de l'iPhone ; connectez-y **le Mac seul** (aucun autre
   appareil). Sur l'iPhone, vérifiez qu'une seule connexion est indiquée.
3. Relancez le programme sur le Mac (nouvelles autorités, nouvelles empreintes), appuyez sur
   Entrée. L'adresse affichée doit être de la forme `172.20.10.x` « (partage de connexion d'un
   iPhone) » ; sinon notez l'adresse affichée.
4. Tapez `h` puis Entrée. Si le Mac affiche « ATTENTION : … autre(s) appareil(s) vu(s)
   récemment » et que l'iPhone n'indique pas « 1 connexion », tapez `q` et reprenez l'étape 2.
   Dans **Safari** sur l'iPhone, ouvrez l'adresse
   `http://172.20.10.x:47823/profil.mobileconfig` affichée par le Mac, autorisez le
   téléchargement, puis installez le profil comme en A5.
   - Si le Terminal affiche « ATTENTION : un AUTRE appareil que l'iPhone a demandé le profil » :
     **n'installez rien**, supprimez tout profil téléchargé, tapez `q`, changez le mot de passe du
     partage de connexion et recommencez. Si ce message apparaît alors que l'iPhone indique bien
     « 1 connexion », notez-le (ligne 14 du tableau).
5. **Comparez les trois empreintes en entier** (commande `e` pour les réafficher) : c'est la
   seule protection de cette voie. Puis activez la confiance (A7).
6. Ouvrez l'icône « PCR diag » : les tests se relancent. Testez la caméra. Recopiez le
   **code B** du téléphone, puis tapez `r` et recopiez le **code Mac B**. Tapez `q`.

## 5. Fin du test (obligatoire)

À faire même si le test a été interrompu en cours de route.

1. Dans l'icône « PCR diag » : **Effacer les clés de test**.
2. Supprimez l'icône de l'écran d'accueil (cela efface aussi son stockage).
3. Supprimez les données laissées dans **Safari** (pages ouvertes aux étapes A8 et A13) :
   *Réglages › Safari › Avancé › Données de sites web* › ligne `<nom-du-mac>.local` (et l'adresse
   IP si elle apparaît) › *Supprimer*.
4. Supprimez le profil : *Réglages › Général › VPN et gestion de l'appareil* › profil ›
   *Supprimer le profil*. Les autorités de test ne sont alors plus approuvées. Vérifiez dans
   *Réglages › Général › Informations › Réglages des certificats* qu'aucune autorité « PCR
   Manager diagnostic » ne reste. (iOS le supprime de toute façon au bout de 24 heures.)
5. Sur le Mac : `q` si le programme tourne encore, puis supprimez le dossier téléchargé. Le
   programme n'installe aucune autorité sur le Mac (rien à retirer du Trousseau).

## 6. Résultats à renvoyer

Recopiez et complétez ce tableau, puis envoyez-le :

| # | Élément | Résultat |
|---|---------|----------|
| 1 | Version d'iOS (*Réglages › Général › Informations*) ; attendu 27.2.1 ou plus récent | iOS 27.2.1 (07/12/2026) |
| 2 | Modèle de l'iPhone ; attendu iPhone 12 Pro | iPhone 12 Pro (07/12/2026) |
| 3 | Version de macOS | |
| 4 | Alerte du pare-feu apparue (oui / non / pare-feu désactivé) | |
| 5 | Profil reçu par AirDrop depuis le Mac (oui / non + message) | |
| 6 | Empreintes affichées par iOS et identiques (oui / non / non affichées) | |
| 7 | Nombre d'autorités visibles dans *Réglages des certificats* (0 à 3) | |
| 8 | Page ouverte par le nom `.local` / par l'IP / aucune (Wi-Fi de l'établissement) | |
| 9 | Page `:47822` dans Safari : erreur ou « Connexion sécurisée réussie » | |
| 10 | Code A1 (téléphone) | |
| 11 | Code A2 (après fermeture, `IDBP`) | |
| 12 | Code A3 (hors ligne, `HL`) | |
| 13 | Code Mac A | |
| 14 | Partage de connexion : adresse du Mac, profil téléchargé (oui / non), message « autre appareil » (oui / non) | |
| 15 | Code B (téléphone) et code Mac B | |
| 16 | Caméra : autorisation redemandée à chaque ouverture de l'icône ? | |
| 17 | Remarques (messages d'erreur exacts, lenteurs) | |

## 7. Lecture des codes (pour l'équipe)

Code du téléphone : `PCR-P1 v2 ID=… iOS=… SAF=… APP=… ORIG=… PWA=… SC=… F=… SHA=… ECDH=… HKDF=…
GCM=… IDB=… IDBP=… SW=… SWC=… HL=… CAM=… LOC=… IP=… NC1=… NC2=… NC2IP=… FAM=… POST=…`
(`1` = oui, `0` = non, `-` = non testé).

| Clé | Sens | Attendu |
|-----|------|---------|
| `ID` | Identifiant tiré au hasard à chaque ouverture de la page : relie un code du Terminal à l'iPhone qui l'a produit | identique à celui de l'iPhone |
| `iOS`, `SAF`, `APP` | Version d'iOS et de Safari lues dans l'agent utilisateur, type d'appareil. Une application d'écran d'accueil n'annonce pas toujours `SAF`. | `iOS` = ligne 1 du tableau |
| `ORIG` | Page ouverte par le nom `.local` ou par l'IP | `local` |
| `PWA` | Ouvert depuis l'icône de l'écran d'accueil | `1` |
| `SC` | Contexte sécurisé (HTTPS approuvé) | `1` |
| `F` | API présentes : `S` Web Crypto, `I` IndexedDB, `W` service worker, `M` caméra, `A` AbortController, `T` TextEncoder ; `b` = BarcodeDetector (information pour le lot P4) ; `-` = absente | `SIWMAT` + `b` ou `-` |
| `SHA`, `ECDH`, `HKDF`, `GCM` | Primitives du chiffrement de bout en bout (§ 5.3), avec vecteurs de test officiels | `1` |
| `IDB` | Clé ECDH non extractible rangée puis relue dans IndexedDB | `1` |
| `IDBP` | Clé rangée lors d'une ouverture PRÉCÉDENTE de la page et retrouvée (`-` au premier lancement et après « Relancer les tests ») | `1` en A2 |
| `SW`, `SWC` | Service worker en place (enregistré, ou déjà contrôleur de la page hors ligne), page contrôlée | `1` |
| `HL` | Page servie par le service worker sans le Mac | `1` en A3 |
| `CAM` | Image reçue de la caméra dans l'application d'écran d'accueil | `1` |
| `LOC`, `IP` | Mac joignable en HTTPS par le nom `.local`, par l'IP (option B) | `1` |
| `NC1` | Autorité 2 (contrainte compatible) acceptée | `1` |
| `NC2`, `NC2IP` | Autorité 3 (contrainte incompatible) acceptée par le nom, par l'IP | **`0`** si iOS applique *Name Constraints* |
| `FAM` | Famille d'adresse utilisée par l'iPhone (`4` / `6`) | information (choix IPv6 du § 4.1) |
| `POST` | Requête `POST` de même origine avec en-tête `Origin` acceptée | `1` |

Code du Mac : `MAC-P1 v3 macOS=… V4=… V6=… HS=… PF=… BA=… GEN=… TLS=… P1=ok/refus/autre
P2=ok/refus/autre P3=ok/refus/autre SRC=… HOTE=… ORIG=… LIM=… HSP=… HSR=…` : nombre d'adresses IPv4 / IPv6
d'écoute, partage de connexion détecté, pare-feu activé / « tout bloquer », durée de création des
autorités (ms, coût sur le Mac), durée moyenne d'une poignée de main TLS (ms), puis par port :
connexions réussies / certificat refusé par le téléphone (alerte TLS de certificat) / autres
échecs (fermeture, délai, préconnexion abandonnée : ce ne sont PAS des refus). `P3` : refus
attendus si *Name Constraints* est appliquée. Enfin : appareils hors réseau ignorés, en-têtes
refusés, connexions refusées faute de place (`LIM`), profil servi par le partage de connexion,
demandes du profil refusées à un autre appareil que l'iPhone (`HSR`, attendu `0`).

**Conclusions attendues** :

- `NC1=1`, `NC2=0`, `NC2IP=0` (et page `:47822` en erreur) : iOS applique *Name Constraints* →
  l'autorité de l'option A peut porter la contrainte ; l'option B devient défendable
  (décision 13).
- `NC2=1` ou `NC2IP=1` : iOS **n'applique pas** la contrainte → l'option B laisserait sur le Mac
  une clé capable de signer pour n'importe quel site : décision 13 à prendre (proposé : renoncer
  à l'option B).
- `NC1=0` alors que `LOC=1` : iOS refuse une autorité contrainte → option A sans contrainte.
- `LOC=0`, `IP=1` : le nom `.local` ne passe pas sur ce réseau (multicast bloqué) → option B ou
  partage de connexion.
- Aucune page et aucune ligne « Connexion » dans le Terminal : isolation des clients ou pare-feu
  sur le Wi-Fi de l'établissement → partage de connexion (décision 3).

## 8. Limites connues

- La clé de chaque autorité est abandonnée aussitôt après la signature et n'est jamais écrite ;
  mais les bibliothèques utilisées (`rcgen`, `ring`) n'effacent pas leurs tampons mémoire à la
  libération : la clé peut subsister dans la mémoire du programme jusqu'à sa fermeture. À
  traiter au lot P2 (tampon effacé explicitement) si l'option A est retenue.
- `rustls` signale son fournisseur `ring` comme obsolète (pas d'échange de clés post-quantique) :
  sans effet sur ce diagnostic local ; à réévaluer pour le serveur du lot P2.
- Le programme est construit par la CI et non signé par Apple (voir § 2).
- Les tests de contraintes reposent sur des requêtes « sans CORS » : un refus peut aussi venir
  d'un délai réseau (8 s). Le Terminal (« Certificat refusé par le téléphone … autorité 3 »,
  compté dans la 2ᵉ valeur de `P3`) et la page `:47822` (A13) le confirment.
- Les codes reçus par le Mac peuvent venir de n'importe quel appareil du même réseau : seul le
  code affiché sur l'iPhone fait foi (vérifier l'`ID`).
- Chaque connexion dispose de 15 s au total et le Mac en accepte 32 à la fois ; au-delà, la
  ligne « Trop de connexions simultanées » apparaît dans le Terminal : relancer les tests.
- Les incidents répétés (appareil hors réseau, en-tête refusé, trop de connexions) ne sont
  affichés que 5 fois chacun, pour qu'un appareil du réseau ne puisse pas noyer le Terminal ; ils
  restent comptés dans le code du Mac.
- Une interruption par Ctrl-C (au lieu de `q`) laisse le dossier du profil (certificats publics
  seulement, aucune clé) dans le dossier temporaire ; il est effacé au lancement suivant s'il a
  plus de 70 minutes. La clé du certificat serveur reste aussi en mémoire jusqu'à la fermeture
  du programme (même limite que ci-dessus).
