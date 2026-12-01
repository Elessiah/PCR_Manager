# TODO — retours utilisateur

Liste de travail du gestionnaire de lots (`/pcr-manager`). Un lot = une branche + une PR.
Cocher `- [x]` un élément dans le commit qui le corrige. « décision requise » = attendre l'arbitrage avant de coder.

Décisions (2026-11-30) :
- Dates affichées et saisies au format **JJ/MM/AAAA** partout ; stockage ISO `AAAA-MM-JJ` inchangé.
- « Compétences requises » : gérées uniquement dans la page Compétences ; l'onglet Habilitation du travailleur affiche ses compétences et leur statut.
- Fiche établissement (lot D) : trois sections comme le K-bis — K-bis (existant), numéro d'enregistrement (échéance, rappel 6 mois avant, document joint), inventaire IRSN (date d'envoi, échéance par défaut envoi + 1 an modifiable, rappel 1 mois avant, document joint) ; alertes dans le tableau de bord et la page Actions, import/export.

## Lot A — Correctifs bloquants (fix)

- [x] **A1 · Habilitation › Visite médicale : plantage à la saisie de la date.** L'app plante dès qu'on tape plus de 4 caractères dans la date de la visite. Reproduire (saisie caractère par caractère), corriger la cause (date partielle/invalide parsée ou passée au calcul d'échéance), test de non-régression. Vérifier les autres champs date de l'onglet Habilitation (`src/modules/travailleurs/HabilitationTab.tsx`).
  - Clos (2026-11-30) : le plantage ne se produit plus en version 1.0.2 (confirmé par l'utilisateur) ; tests de non-régression conservés (`HabilitationForms.test.tsx`).
- [x] **A2 · Contrôles qualité : impossible de saisir les CQ internes.** Seul le CQ externe se saisit ; ensuite l'app affiche les contrôles à prévoir mais on ne peut pas les saisir/réaliser. Permettre la saisie (date de réalisation, résultat) de chaque CQ interne prévu (`src/modules/appareils/ControlesQualiteSection.tsx`, `src-tauri/src/commands/controle_qualite.rs`).
- [x] **A3 · Contrôles qualité : exactement 3 CQ internes par cycle.** Après un CQ externe : CQI partiel à 3 mois, CQI complet à 6 mois, CQI partiel à 9 mois — rien d'autre. Vérifier que l'affichage, la génération et les alertes (`src/lib/cqCycles.ts`, Rust, tableau de bord, Actions) respectent cette règle et corriger tout écart.

## Lot B — Formats de date (fix)

- [x] **B1 · Fiche travailleur : date de naissance** actuellement au format `1976-04-12` → afficher et saisir en JJ/MM/AAAA.
- [x] **B2 · Fiche travailleur : début d'activité** actuellement au format `2016/11/02` → afficher et saisir en JJ/MM/AAAA.
- [x] **B3 · Harmonisation** : un seul composant/utilitaire de date pour tous les champs date de l'app (fiches, modales, listes, exports affichés), même format JJ/MM/AAAA. Import/export de données inchangés (ISO).
  - Fait : saisie unique `DateInput` + utilitaires `src/lib/dates.ts` (`formatDateFr`, `normalizeDateValue`) ; les dates enregistrées dans un ancien format (« 2016/11/02 », « 1976-04-12 00:00:00 », « 02/11/2016 ») s'affichent en JJ/MM/AAAA et sont réenregistrées en ISO à la prochaine modification de la fiche.
  - Décision (01/12/2026) : oui, conversion en ISO par une migration et à l'import → B4.
- [x] **B4 · Conversion des dates anciennes** : migration 6 qui réécrit en ISO `AAAA-MM-JJ` toute date enregistrée dans un ancien format lisible (« 2016/11/02 », « 1976-04-12 00:00:00 », « 02/11/2016 »), dans toutes les colonnes de date de toutes les tables (mêmes règles que `date_enregistree_iso`) ; une valeur illisible ou impossible (31/02, année hors 1900–2200) est laissée telle quelle, jamais effacée. L'import convertit de même toutes les dates du fichier dès sa lecture ; les contrôles qualité convertis sont réalignés statut ⇔ date (règles de la migration 4).

## Lot C — Compétences requises (feat)

- [x] **C1 · Retirer « Compétences requises » de la fiche appareil** (`src/modules/appareils/AppareilFiche.tsx`).
- [x] **C2 · Afficher les compétences dans l'habilitation du travailleur** (onglet Habilitation) avec leur statut (valide / à renouveler / expirée). Gestion de la liste uniquement dans la page Compétences. Vérifier ce que deviennent les données existantes liées aux appareils (`travailleur_appareil`, `CompetencesAppareilSubsheet.tsx`) — aucune perte de données ; si une migration est nécessaire, « décision requise » avant de supprimer quoi que ce soit.
- [x] **C3 · Compétences générales d'un travailleur sans appareil** — décision requise : `competences_ok` vaut « vrai » dès qu'aucun appareil n'est assigné (`verify_competences_ok`, vérité vide), donc les compétences générales non validées n'apparaissent ni dans Actions ni dans les compteurs, alors que l'onglet Habilitation les montre « Non validée ». Faut-il les exiger aussi sans appareil ?
  - Décision (30/11/2026) : « fine as is » : un travailleur sans appareil n'est pas tenu d'avoir validé les compétences générales ; comportement conservé.
- [x] **C4 · Retrait d'un appareil concerné** — décision requise : décocher un appareil d'une compétence (page Compétences, avertissement affiché) supprime les validations des travailleurs pour ce couple (comportement hérité de la fiche appareil, `appareil_competence_remove`). Conserver ces validations à la place ?
  - Décision (30/11/2026) : conserver les validations à part. Décocher un appareil ne supprime plus rien : validations gardées, plus exigées ni comptées manquantes, exportées/importées, retrouvées telles quelles si l'appareil est recoché ; la double confirmation est remplacée par une information. Aucune migration (`requis` existant).

## Lot D — Fiche établissement : K-bis, numéro d'enregistrement, inventaire IRSN (feat)

La fiche établissement comporte trois sections (« fenêtres ») sur le modèle de `KbisSection`.

- [x] **D0 · Document K-bis** : déjà en place, à conserver tel quel.
- [x] **D1 · Numéro d'enregistrement** : numéro + date d'échéance + document joint (PDF) comme le K-bis. Rappel 6 mois avant l'échéance, puis « échu » après la date (nouvelle migration, commande Rust, `api.ts`, mock `dev-data.ts`).
- [x] **D2 · Inventaire IRSN** : date d'envoi + date d'échéance (saisie manuelle, par défaut date d'envoi + 1 an, modifiable) + document joint comme le K-bis. Rappel 1 mois avant l'échéance, puis « échu » après la date.
- [x] **D3 · Alertes et données** : alertes D1/D2 dans le tableau de bord et la page Actions (cohérentes avec `src/lib/alertDelays*`), import/export, migration, mock `dev-data.ts`.

## Hors lot

<!-- Problèmes trouvés en dehors du périmètre d'un lot. -->

- [x] **H4 · Dates héritées dans les calculs de statut** : `Actions.tsx` (~l. 123) et `Dashboard.tsx` (~l. 260) choisissent la dernière vérification avec `new Date(date_realisation)` ; une date héritée « 02/11/2016 » y est lue au format américain (11 février) ou NaN, d'où une mauvaise « dernière » vérification et une échéance fausse. Les comparaisons de chaînes ISO (statuts, alertes) sont aussi faussées par ces valeurs. À comparer sur `normalizeDateValue(...)`. Trouvé pendant le lot B (revue).
  - Fait (lot B, B4) : dernière vérification choisie par `latestVerifications` (`src/lib/deadlines.ts`, jours normalisés, date illisible jamais retenue) dans Actions, le tableau de bord, la barre latérale, la cloche et `appareilGlobalStatus` ; `statusFromDate` lit les échéances héritées ; la migration 6 réécrit en ISO les dates héritées en base.
- [x] **Import · établissement existant** : à l'import d'une sauvegarde, `INSERT OR IGNORE` laisse intacte la ligne `etablissement` n°1 déjà créée au premier lancement : dénomination, SIRET, adresse… de la sauvegarde ne sont pas repris (seules les échéances vides du lot D sont complétées). Trouvé pendant le lot D.
  - décision (30/11/2026) : « Faire un système de résolution de conflits comme git ou alors simple, faire une copie. » → variante git : étape « conflits » dans l'import (valeur actuelle / valeur importée, choix par champ, garder par défaut, « Tout garder » / « Tout importer ») ; champ vide sur le poste → valeur importée sans question (numéro d'enregistrement / IRSN : groupe entier vide) ; rien n'est écrit avant confirmation, « Annuler l'import » ne modifie rien ; documents joints jamais modifiés. Fait sur le lot D (`data_import_analyser` + choix dans `data_import_encrypted`).
- [x] **H1 · Code mort `ControlesQualiteSection.tsx` / `ControleQualiteFormModal`** : non utilisés par l'application (seulement par `ControlesQualiteSection.test.tsx`) ; le formulaire libre proposait de créer des CQ internes (désormais refusés par le backend). À supprimer en déplaçant les tests utiles (`validateControle`, `VerificationsSection`).
- [x] **H2 · Données CQ héritées / importées incohérentes** : un CQ « Réalisé » sans date de réalisation (ancien formulaire ou fichier importé) s'affiche « Réalisé le — » ; un ancien CQ externe « planifié » ne peut être ni réalisé ni supprimé depuis l'interface (aucun bouton de suppression d'un CQ externe). Le tableau de bord et la page Actions comptent un tel externe planifié du cycle courant (en retard / à prévoir) alors que le statut de l'appareil ne regarde que les internes. Décision requise : normaliser ces lignes par une migration (statut ⇔ date) et/ou ajouter une suppression d'un CQ externe sur la fiche appareil.
  - Décision 2026-11-30 (les deux) : migration 4 + import alignent le statut sur la date (« Réalisé » sans date d'un interne du cycle courant → « Planifié », date passée sans statut → « Réalisé », « En retard » avant l'échéance → « Planifié ») ; bouton « Supprimer » sur chaque CQ externe de la fiche appareil (cycle courant et historique), confirmation en ligne : internes non réalisés supprimés, internes réalisés conservés détachés.
- [x] **H3 · CQ incohérents laissés tels quels par la migration 4** : décision de l'utilisateur (30/11/2026) : lignes conservées « Réalisé », ni suppression ni changement de statut automatique ; pastille « Date à compléter » (ou « Date à vérifier » si la date est future) sur la fiche appareil (cycle courant et historique) avec « Compléter la date » / « Corriger la date » (modale de réalisation ; un CQ externe n'y modifie que sa date, une date absente ou future étant la seule exception à l'immutabilité de ses dates). Non comptées dans le tableau de bord, la page Actions ni la barre latérale (jamais « en retard »). Problème d'origine : (a) « Réalisé » sans date d'un CQ externe : ses dates ne se modifient pas, redevenu planifié il ne pourrait plus être réalisé et la référence du cycle changerait (il peut désormais être supprimé) ; (b) « Réalisé » sans date d'un interne détaché ou d'un ancien cycle : hors cycle courant, redevenu planifié il ne pourrait plus être saisi (« manqué » dans l'historique) ; (c) « Réalisé » sans date dont le passage en planifié ferait supprimer une ligne par le nettoyage des doublons (perte de « réalisé par » / observations) ; (d) date de réalisation dans le futur (faute de frappe ou contrôle à venir ?) ; (e) « Réalisé » sans date d'un interne créé à la main hors des jalons 3 / 6 / 9 mois, ou dont le jalon est déjà occupé par un autre interne (le repasser planifié ajouterait un 4ᵉ interne en retard au cycle). Les ids sont écrits dans le journal (`[migration 4]`, `[import]`).
