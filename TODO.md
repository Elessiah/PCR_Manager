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

- [x] **C1 · Retirer « Compétences requises » de la fiche appareil** (`src/modules/appareils/AppareilFiche.tsx`).
- [x] **C2 · Afficher les compétences dans l'habilitation du travailleur** (onglet Habilitation) avec leur statut (valide / à renouveler / expirée). Gestion de la liste uniquement dans la page Compétences. Vérifier ce que deviennent les données existantes liées aux appareils (`travailleur_appareil`, `CompetencesAppareilSubsheet.tsx`) — aucune perte de données ; si une migration est nécessaire, « décision requise » avant de supprimer quoi que ce soit.
- [ ] **C3 · Compétences générales d'un travailleur sans appareil** — décision requise : `competences_ok` vaut « vrai » dès qu'aucun appareil n'est assigné (`verify_competences_ok`, vérité vide), donc les compétences générales non validées n'apparaissent ni dans Actions ni dans les compteurs, alors que l'onglet Habilitation les montre « Non validée ». Faut-il les exiger aussi sans appareil ?
- [ ] **C4 · Retrait d'un appareil concerné** — décision requise : décocher un appareil d'une compétence (page Compétences, avertissement affiché) supprime les validations des travailleurs pour ce couple (comportement hérité de la fiche appareil, `appareil_competence_remove`). Conserver ces validations à la place ?

## Lot D — Fiche établissement : numéro d'enregistrement (feat)

- [ ] **D1 · Numéro d'enregistrement** + **date d'échéance** dans la fiche établissement (nouvelle migration, commande Rust, `api.ts`, mock `dev-data.ts`, import/export).
- [ ] **D2 · Rappel 6 mois avant l'échéance** : alerte dans le tableau de bord et la page Actions à partir de J-6 mois, puis « échue » après la date (cohérent avec `src/lib/alertDelays*`).

## Hors lot

<!-- Problèmes trouvés en dehors du périmètre d'un lot. -->
