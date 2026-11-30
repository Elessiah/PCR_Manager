# TODO — retours utilisateur

Liste de travail du gestionnaire de lots (`/pcr-manager`). Un lot = une branche + une PR.
Cocher `- [x]` un élément dans le commit qui le corrige. « décision requise » = attendre l'arbitrage avant de coder.

Décisions (2026-11-30) :
- Dates affichées et saisies au format **JJ/MM/AAAA** partout ; stockage ISO `AAAA-MM-JJ` inchangé.
- « Compétences requises » : gérées uniquement dans la page Compétences ; l'onglet Habilitation du travailleur affiche ses compétences et leur statut.

## Lot A — Correctifs bloquants (fix)

- [ ] **A1 · Habilitation › Visite médicale : plantage à la saisie de la date.** L'app plante dès qu'on tape plus de 4 caractères dans la date de la visite. Reproduire (saisie caractère par caractère), corriger la cause (date partielle/invalide parsée ou passée au calcul d'échéance), test de non-régression. Vérifier les autres champs date de l'onglet Habilitation (`src/modules/travailleurs/HabilitationTab.tsx`).
- [ ] **A2 · Contrôles qualité : impossible de saisir les CQ internes.** Seul le CQ externe se saisit ; ensuite l'app affiche les contrôles à prévoir mais on ne peut pas les saisir/réaliser. Permettre la saisie (date de réalisation, résultat) de chaque CQ interne prévu (`src/modules/appareils/ControlesQualiteSection.tsx`, `src-tauri/src/commands/controle_qualite.rs`).
- [ ] **A3 · Contrôles qualité : exactement 3 CQ internes par cycle.** Après un CQ externe : CQI partiel à 3 mois, CQI complet à 6 mois, CQI partiel à 9 mois — rien d'autre. Vérifier que l'affichage, la génération et les alertes (`src/lib/cqCycles.ts`, Rust, tableau de bord, Actions) respectent cette règle et corriger tout écart.

## Lot B — Formats de date (fix)

- [ ] **B1 · Fiche travailleur : date de naissance** actuellement au format `1976-04-12` → afficher et saisir en JJ/MM/AAAA.
- [ ] **B2 · Fiche travailleur : début d'activité** actuellement au format `2016/11/02` → afficher et saisir en JJ/MM/AAAA.
- [ ] **B3 · Harmonisation** : un seul composant/utilitaire de date pour tous les champs date de l'app (fiches, modales, listes, exports affichés), même format JJ/MM/AAAA. Import/export de données inchangés (ISO).

## Lot C — Compétences requises (feat)

- [ ] **C1 · Retirer « Compétences requises » de la fiche appareil** (`src/modules/appareils/AppareilFiche.tsx`).
- [ ] **C2 · Afficher les compétences dans l'habilitation du travailleur** (onglet Habilitation) avec leur statut (valide / à renouveler / expirée). Gestion de la liste uniquement dans la page Compétences. Vérifier ce que deviennent les données existantes liées aux appareils (`travailleur_appareil`, `CompetencesAppareilSubsheet.tsx`) — aucune perte de données ; si une migration est nécessaire, « décision requise » avant de supprimer quoi que ce soit.

## Lot D — Fiche établissement : K-bis, numéro d'enregistrement, inventaire IRSN (feat)

La fiche établissement comporte trois sections (« fenêtres ») sur le modèle de `KbisSection`.

- [x] **D0 · Document K-bis** : déjà en place, à conserver tel quel.
- [x] **D1 · Numéro d'enregistrement** : numéro + date d'échéance + document joint (PDF) comme le K-bis. Rappel 6 mois avant l'échéance, puis « échu » après la date (nouvelle migration, commande Rust, `api.ts`, mock `dev-data.ts`).
- [x] **D2 · Inventaire IRSN** : date d'envoi + date d'échéance (saisie manuelle, par défaut date d'envoi + 1 an, modifiable) + document joint comme le K-bis. Rappel 1 mois avant l'échéance, puis « échu » après la date.
- [x] **D3 · Alertes et données** : alertes D1/D2 dans le tableau de bord et la page Actions (cohérentes avec `src/lib/alertDelays*`), import/export, migration, mock `dev-data.ts`.

## Hors lot

<!-- Problèmes trouvés en dehors du périmètre d'un lot. -->

- [x] **Import · établissement existant** : à l'import d'une sauvegarde, `INSERT OR IGNORE` laisse intacte la ligne `etablissement` n°1 déjà créée au premier lancement : dénomination, SIRET, adresse… de la sauvegarde ne sont pas repris (seules les échéances vides du lot D sont complétées). Trouvé pendant le lot D.
  - décision (30/11/2026) : « Faire un système de résolution de conflits comme git ou alors simple, faire une copie. » → variante git : étape « conflits » dans l'import (valeur actuelle / valeur importée, choix par champ, garder par défaut, « Tout garder » / « Tout importer ») ; champ vide sur le poste → valeur importée sans question (numéro d'enregistrement / IRSN : groupe entier vide) ; rien n'est écrit avant confirmation, « Annuler l'import » ne modifie rien ; documents joints jamais modifiés. Fait sur le lot D (`data_import_analyser` + choix dans `data_import_encrypted`).
