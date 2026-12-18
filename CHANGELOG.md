# Changelog

## [2.0.2](https://github.com/Elessiah/PCR_Manager/compare/v2.0.1...v2.0.2) (2026-12-18)


### Corrections

* **signature:** contrôle de l'exécutable livré dans l'installeur, signature au build ([#172](https://github.com/Elessiah/PCR_Manager/issues/172)) ([efad227](https://github.com/Elessiah/PCR_Manager/commit/efad227d4bf8b99dfd7e568543887088a6941890))

## [2.0.1](https://github.com/Elessiah/PCR_Manager/compare/v2.0.0...v2.0.1) (2026-12-17)


### Corrections

* **dates:** une frappe juste après le préremplissage n'est plus remplacée ([#170](https://github.com/Elessiah/PCR_Manager/issues/170)) ([80b30b2](https://github.com/Elessiah/PCR_Manager/commit/80b30b2deeee414d5be9e51e5f99475b316c4491))
* **windows:** démarrage de l'application (COM avant WebView2) et signature sur le Dell ([#168](https://github.com/Elessiah/PCR_Manager/issues/168)) ([d371bb1](https://github.com/Elessiah/PCR_Manager/commit/d371bb10a626ec1a048854423cbc2eab34d78e58))

## [2.0.0](https://github.com/Elessiah/PCR_Manager/compare/v1.9.0...v2.0.0) (2026-12-16)


### ⚠ BREAKING CHANGES

* **windows:** le client ne fonctionne plus que sur Windows 11 ; macOS et iOS ne sont plus pris en charge.

### Nouveautés

* **windows:** clé de la base protégée par Windows Hello et le TPM (lots W2, W3) ([#162](https://github.com/Elessiah/PCR_Manager/issues/162)) ([ff041ad](https://github.com/Elessiah/PCR_Manager/commit/ff041ad309c24fffe52077caee4ef2ec4bb9426f))
* **windows:** durcissement de Windows et signature de l'installeur (lot W5) ([#163](https://github.com/Elessiah/PCR_Manager/issues/163)) ([efd4050](https://github.com/Elessiah/PCR_Manager/commit/efd405054fc963c3a92f29a4cce3b67f81ac75b4))
* **windows:** frontend pour WebView2 et retrait de la CI macOS (lot W4) ([#160](https://github.com/Elessiah/PCR_Manager/issues/160)) ([2dd3cf5](https://github.com/Elessiah/PCR_Manager/commit/2dd3cf5152b4b45ce0d13c65a0cab9741dacbfb4))
* **windows:** retrait de macOS, client Windows uniquement (lot W7) ([#164](https://github.com/Elessiah/PCR_Manager/issues/164)) ([eb0abd3](https://github.com/Elessiah/PCR_Manager/commit/eb0abd38bf20aad1682820eaef71267c9cb8817b))
* **windows:** socle multiplateforme du client (lot W1) ([#158](https://github.com/Elessiah/PCR_Manager/issues/158)) ([7631d56](https://github.com/Elessiah/PCR_Manager/commit/7631d563c78f40eba8ba04506aa8ebd1bdaca863))

## [1.9.0](https://github.com/Elessiah/PCR_Manager/compare/v1.8.0...v1.9.0) (2026-12-09)


### Nouveautés

* **travailleurs:** import d'une liste de travailleurs depuis Excel (lot V) ([#152](https://github.com/Elessiah/PCR_Manager/issues/152)) ([cb41412](https://github.com/Elessiah/PCR_Manager/commit/cb4141227f7b5ef6741aecede13c244f56fc39f2))


### Corrections

* **deps:** plist 1.10.5 pour retirer quick-xml 0.39 (RUSTSEC-2026-0194, -0195) ([#154](https://github.com/Elessiah/PCR_Manager/issues/154)) ([ecfe29e](https://github.com/Elessiah/PCR_Manager/commit/ecfe29eed5774c005411cb512339e0192ced354d))

## [1.8.0](https://github.com/Elessiah/PCR_Manager/compare/v1.7.0...v1.8.0) (2026-12-08)


### Nouveautés

* **actions:** filtres par statut et par catégorie, en couleur (lot U) ([#148](https://github.com/Elessiah/PCR_Manager/issues/148)) ([6ea24b8](https://github.com/Elessiah/PCR_Manager/commit/6ea24b89dc6a4c06577de190d875361bb69661e2))
* **appareils:** historique des contrôles qualité, vérifications et maintenances (lot R) ([#144](https://github.com/Elessiah/PCR_Manager/issues/144)) ([9c8b0df](https://github.com/Elessiah/PCR_Manager/commit/9c8b0df6bfec05cc74dbfd5e119e04821c15d04b))
* **etablissements:** plusieurs entreprises et changement rapide (lot T) ([#149](https://github.com/Elessiah/PCR_Manager/issues/149)) ([1242d1f](https://github.com/Elessiah/PCR_Manager/commit/1242d1f7a175271babb5024c0268df73f0ddb711))
* **sauvegarde:** format PCREXP03 par morceaux, sans limite de taille des documents (lot S) ([#146](https://github.com/Elessiah/PCR_Manager/issues/146)) ([6a5aa16](https://github.com/Elessiah/PCR_Manager/commit/6a5aa16e0cdaa3f57f78a29d179a470a39fd96ee))


### Corrections

* clic dans les calendriers sur Safari, e-mails longs et perte de date d'habilitation ([#147](https://github.com/Elessiah/PCR_Manager/issues/147)) ([31ac268](https://github.com/Elessiah/PCR_Manager/commit/31ac2687d605b7f47247d5143385c3e680230cb1))

## [1.7.0](https://github.com/Elessiah/PCR_Manager/compare/v1.6.0...v1.7.0) (2026-12-07)


### Nouveautés

* **etablissement:** modification section par section ([#118](https://github.com/Elessiah/PCR_Manager/issues/118)) ([81fac2f](https://github.com/Elessiah/PCR_Manager/commit/81fac2f1bc685b0aa8a8560f39ae1342a5ccadd4))
* **fiches:** modification section par section des fiches travailleur et appareil ([#134](https://github.com/Elessiah/PCR_Manager/issues/134)) ([3c08d23](https://github.com/Elessiah/PCR_Manager/commit/3c08d23f820980f6a8d57eb3ed1214426e8737d1))
* **saisie-telephone:** outil de diagnostic du réseau réel (lot P1) ([#120](https://github.com/Elessiah/PCR_Manager/issues/120)) ([77424a5](https://github.com/Elessiah/PCR_Manager/commit/77424a50f324a303e082194a443b8f0533d4ed7e))
* **securite:** préparation post-quantique et sauvegardes PCREXP02 (lot Q) ([#136](https://github.com/Elessiah/PCR_Manager/issues/136)) ([1614087](https://github.com/Elessiah/PCR_Manager/commit/1614087b994f0f354ee14f96b7eefb214937080a))


### Corrections

* **appareils:** calendriers dans les fenêtres Appareils et entête visible sur Catalina ([#115](https://github.com/Elessiah/PCR_Manager/issues/115)) ([3e72ca0](https://github.com/Elessiah/PCR_Manager/commit/3e72ca0fbed08b585291e8fb948258f1961d081f))
* **deps:** mise à jour de serde_json (RUSTSEC-2026-0649) ([#119](https://github.com/Elessiah/PCR_Manager/issues/119)) ([0e6982c](https://github.com/Elessiah/PCR_Manager/commit/0e6982ce2dfceeba769ea26f5d3e31011eb39319))

## [1.6.0](https://github.com/Elessiah/PCR_Manager/compare/v1.5.1...v1.6.0) (2026-12-06)


### Nouveautés

* **auth:** réinitialisation complète depuis l'écran de connexion ([#111](https://github.com/Elessiah/PCR_Manager/issues/111)) ([ff2e868](https://github.com/Elessiah/PCR_Manager/commit/ff2e86878b07ba376ebf318a3cb6b0d3c02cccc3))


### Corrections

* **auth:** une seule demande d'accès au trousseau macOS par connexion ([#109](https://github.com/Elessiah/PCR_Manager/issues/109)) ([dd12030](https://github.com/Elessiah/PCR_Manager/commit/dd12030ac5de0bcbd3d9c77250c0dda716af6b78))
* **compat:** application utilisable sur macOS Catalina (Safari 13.1) ([#108](https://github.com/Elessiah/PCR_Manager/issues/108)) ([9d05273](https://github.com/Elessiah/PCR_Manager/commit/9d05273f84a6b96648f8cb9951141e5db36b66e8))

## [1.5.1](https://github.com/Elessiah/PCR_Manager/compare/v1.5.0...v1.5.1) (2026-12-05)


### Corrections

* **dates:** calendrier intégré, fonctionne sur les anciens macOS ([#106](https://github.com/Elessiah/PCR_Manager/issues/106)) ([f884802](https://github.com/Elessiah/PCR_Manager/commit/f8848022994c8bfde09aea5d5964ffcac2ccd8a0))

## [1.5.0](https://github.com/Elessiah/PCR_Manager/compare/v1.4.0...v1.5.0) (2026-12-05)


### Nouveautés

* **appareils:** contrôles, maintenances et vérification technique interne avec grille PDF ([#104](https://github.com/Elessiah/PCR_Manager/issues/104)) ([d61493d](https://github.com/Elessiah/PCR_Manager/commit/d61493d1b617f81d149a68f999b5ecd57a1a5890))

## [1.4.0](https://github.com/Elessiah/PCR_Manager/compare/v1.3.0...v1.4.0) (2026-12-05)


### Nouveautés

* **formation:** date de formation par appareil à la place des compétences ([#103](https://github.com/Elessiah/PCR_Manager/issues/103)) ([0098aac](https://github.com/Elessiah/PCR_Manager/commit/0098aaccf34afed0813092ca411fab912f085092))


### Corrections

* **securite:** polices embarquées, plus aucun appel à Google Fonts ([#101](https://github.com/Elessiah/PCR_Manager/issues/101)) ([67bab0b](https://github.com/Elessiah/PCR_Manager/commit/67bab0b1c1fec83b6ae1f289880c90f183921e95))

## [1.3.0](https://github.com/Elessiah/PCR_Manager/compare/v1.2.0...v1.3.0) (2026-12-05)


### Nouveautés

* **evaluation:** grille d'évaluation au poste, export PDF et logo de l'établissement ([#100](https://github.com/Elessiah/PCR_Manager/issues/100)) ([2185c6f](https://github.com/Elessiah/PCR_Manager/commit/2185c6fed8c9c0b8bb14b688f7f3d04f70d12181))


### Corrections

* **demarrage:** diagnostiquer un fichier de l'interface qui ne se charge pas ([#96](https://github.com/Elessiah/PCR_Manager/issues/96)) ([9f2afbb](https://github.com/Elessiah/PCR_Manager/commit/9f2afbb8bc526ec384f768eb652f501946024eb6))
* **macos:** compiler l'interface pour le WebKit des Mac plus anciens ([#98](https://github.com/Elessiah/PCR_Manager/issues/98)) ([399af40](https://github.com/Elessiah/PCR_Manager/commit/399af40f8670812aa15e23ed5f6b65be7d113d98))

## [1.2.0](https://github.com/Elessiah/PCR_Manager/compare/v1.1.1...v1.2.0) (2026-12-05)


### Nouveautés

* **demarrage:** progression réelle et version sur l'écran de chargement ([#94](https://github.com/Elessiah/PCR_Manager/issues/94)) ([7f9ba02](https://github.com/Elessiah/PCR_Manager/commit/7f9ba026acb113869aaa015b03d276ee21547083))
* **habilitation:** dosimétrie sans échéance, numéros de travailleur passif et opérationnel ([#93](https://github.com/Elessiah/PCR_Manager/issues/93)) ([24f69a0](https://github.com/Elessiah/PCR_Manager/commit/24f69a02ca0fc829ce2ae89aba278250979ef117))

## [1.1.1](https://github.com/Elessiah/PCR_Manager/compare/v1.1.0...v1.1.1) (2026-12-05)


### Corrections

* **demarrage:** ne plus bloquer la fenêtre sur l'accès au trousseau macOS ([#91](https://github.com/Elessiah/PCR_Manager/issues/91)) ([0c12d16](https://github.com/Elessiah/PCR_Manager/commit/0c12d16b450c6f000e0226520f7a89ba74a89d11))


### Retours en arrière

* retour au développement sous Windows (annule [#86](https://github.com/Elessiah/PCR_Manager/issues/86)) ([#87](https://github.com/Elessiah/PCR_Manager/issues/87)) ([d86169d](https://github.com/Elessiah/PCR_Manager/commit/d86169d407b22111cff1ecf19973b2d43e752d4c))

## [1.1.0](https://github.com/Elessiah/PCR_Manager/compare/v1.0.2...v1.1.0) (2026-12-01)


### Nouveautés

* **competences:** compétences dans l'habilitation, retirées de la fiche appareil ([#83](https://github.com/Elessiah/PCR_Manager/issues/83)) ([98a9466](https://github.com/Elessiah/PCR_Manager/commit/98a946692f901f2bb2c014174c76793741059adb))
* **etablissement:** numéro d'enregistrement et inventaire IRSN avec rappels ([#82](https://github.com/Elessiah/PCR_Manager/issues/82)) ([d6a588f](https://github.com/Elessiah/PCR_Manager/commit/d6a588fbce438bc1f8d76f05c35ff65260aaf82d))


### Corrections

* **dates:** dates affichées et saisies en JJ/MM/AAAA, y compris les valeurs héritées ([#85](https://github.com/Elessiah/PCR_Manager/issues/85)) ([21cd179](https://github.com/Elessiah/PCR_Manager/commit/21cd179cdc80d6eeb14fe23f59be44c41569178f))
* saisie des CQ internes, 3 CQ internes par cycle, données CQ héritées et dates à compléter ([#80](https://github.com/Elessiah/PCR_Manager/issues/80)) ([5840f66](https://github.com/Elessiah/PCR_Manager/commit/5840f66cfa9731f28cb58dd600de91fdde771064))

## [1.0.2](https://github.com/Elessiah/PCR_Manager/compare/v1.0.1...v1.0.2) (2026-11-30)


### Corrections

* **db:** ne jamais supprimer la base et garder le TOTP si le trousseau refuse l'accès ([#78](https://github.com/Elessiah/PCR_Manager/issues/78)) ([9b50efa](https://github.com/Elessiah/PCR_Manager/commit/9b50efa8ea28e07b447d626fcf0ddd20895052b9))

## [1.0.1](https://github.com/Elessiah/PCR_Manager/compare/v1.0.0...v1.0.1) (2026-11-30)


### Corrections

* **cq:** import sans doublons, nettoyage des internes en double, suppression d'un CQ externe ([#61](https://github.com/Elessiah/PCR_Manager/issues/61)) ([c901a0c](https://github.com/Elessiah/PCR_Manager/commit/c901a0c4766bb569647721efbb3398316b9a57fd))
