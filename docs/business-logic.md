# Règles métier — PCR Manager

## Statuts couleur

Le système utilise quatre états pour visualiser l'imminence des tâches de suivi radioprotection :

- **Vert** (`valide`) : délai non atteint
- **Orange** (`a_prevoir`) : délai atteint (action requise dans le délai d'alerte)
- **Rouge** (`en_retard`) : délai dépassé
- **Gris** (`non_applicable`) : pas de date ou information manquante

Le statut est déterminé par la fonction `statusFromDate` via la comparaison entre une date d'échéance et le jour courant :

```ts
export function statusFromDate(
  deadlineIso: string | null | undefined,
  alertMonths: number = 1
): StatusColor {
  if (!deadlineIso) return 'non_applicable';

  const now = new Date();
  const deadline = new Date(deadlineIso);

  if (Number.isNaN(deadline.getTime())) return 'non_applicable';

  if (deadline < now) return 'en_retard';

  const alertThreshold = new Date(now);
  alertThreshold.setMonth(alertThreshold.getMonth() + alertMonths);

  if (deadline <= alertThreshold) return 'a_prevoir';

  return 'valide';
}
```

**Seuil d'alerte par défaut** : `alertMonths = 1` (1 mois avant l'échéance). Certains appels personnalisent ce seuil (ex : 3 mois pour les contrôles qualité complets).

## Habilitation

L'habilitation d'un travailleur est calculée côté Rust par la commande `habilitation_compute()`, qui évalue quatre critères et retourne un statut global :

```rust
pub async fn habilitation_compute(
  travailleur_id: i64, 
  state: tauri::State<'_, DbState>
) -> Result<HabilitationStatus, String>
```

**Trois statuts possibles** :
- `validee` : tous les critères sont satisfaits
- `partielle` : au moins un critère est satisfait (mais pas tous)
- `non_validee` : aucun critère n'est satisfait

**Quatre critères d'habilitation** :

1. **Formation RP Travailleurs** (`formation_rp_ok`) : date de formation ≤ 3 ans
2. **Dosimétrie** (`dosimetries_ok`) : travailleur inscrit aux deux dosimétries, passive et opérationnelle (date d'inscription renseignée ; aucune échéance ni renouvellement, lot E). L'inscription est définitive (décision E3) : `habilitation_dosimetrie_set` exige la date d'inscription, aucun retour à « Non inscrit » ; la date et le numéro (facultatif) restent modifiables. Un travailleur non inscrit reste « partielle » ; le badge d'en-tête de la fiche affiche alors « Partielle » (« Non validée » dès qu'une date est saisie et que le statut backend est `non_validee`, quel que soit l'item le plus urgent, ex. seule la dosimétrie passive inscrite, avec ou sans formation périmée, comme la liste des travailleurs). La date d'inscription ne peut pas être dans le futur (contrôlée aussi par le backend ; une date déjà enregistrée, ancienne saisie, renvoyée inchangée reste acceptée pour compléter le numéro) et le numéro fait au plus 50 caractères. À l'import, une date d'inscription ou un numéro déjà en base n'est jamais remplacé ; ils ne sont repris du fichier que s'ils manquent ; une date d'inscription future (même pour une nouvelle habilitation) ou différente de celle de la base est signalée (« Date(s) non reprise(s) ») ; un numéro invalide (plus de 50 caractères, caractère de contrôle, y compris pour un nouveau travailleur, alors laissé vide) ou différent de celui de la base (chiffres et lettres seulement, casse ignorée) est signalé (« Numéro(s) de dosimétrie non repris »).
3. **Compétences** (`competences_ok`) : formation à chaque appareil assigné (`formations_ok`, lot G : une date de formation pour chaque appareil assigné ; sans appareil, rien n'est exigé) **et** évaluation des compétences (`evaluation_ok`, lot F : pour un travailleur ayant au moins un appareil, la dernière évaluation terminée a tous ses items « Acquis »)
4. **Visite médicale** (`visite_med_ok`) : date de visite médicale ≤ 1 an

Calcul du statut :

```rust
let statut = if formation_rp_ok && dosimetries_ok && competences_ok && visite_med_ok {
    "validee".to_string()
} else if (formation_rp_ok as i32) + (dosimetries_ok as i32) 
         + (competences_ok as i32) + (visite_med_ok as i32) > 0 {
    "partielle".to_string()
} else {
    "non_validee".to_string()
};
```

## Renouvellements

| Élément | Périodicité |
|--------|------------|
| Formation RP Travailleurs | 3 ans |
| Formation RP Patients | 7 ans |
| Vérification annuelle interne | 1 an |
| Vérification triennale externe | 3 ans |

Ces durées sont codifiées dans `src-tauri/src/commands/habilitation.rs` (durations de validation) et `db/schema.sql` (calculs de dates pour les vérifications techniques).

## Page Actions — Agrégation des échéances réglementaires

La page `/actions` (`src/modules/actions/Actions.tsx`) collecte toutes les échéances réglementaires de l'application en une liste unifiée et triée, quel que soit le domaine source (travailleur ou appareil).

### Sources de données et calcul des échéances

**Par travailleur** (via `api.habilitation.getForTravailleur`) — 3 items datés générés par travailleur, même si la date est absente, plus un item par dosimétrie non inscrite :

| Item | Champ source | Calcul de l'échéance |
|------|-------------|----------------------|
| Dosimétrie passive | `dosimetrie_passive_date` | aucune (lot E) : item généré seulement si non inscrit, statut **Non inscrit** |
| Dosimétrie opérationnelle | `dosimetrie_operationnelle_date` | aucune (lot E) : item généré seulement si non inscrit, statut **Non inscrit** |
| Formation RP travailleurs | `formation_rp_travailleurs_date` | date + 3 ans |
| Formation RP patients | `formation_rp_patients_date` | date + 7 ans |
| Visite médicale | `visite_medicale_date_peremption` (prioritaire) sinon `visite_medicale_date + durée_mois` sinon `visite_medicale_date + 1 an` | voir colonne gauche |

Si la date source est absente (`null`), l'item est généré avec `deadline: null` → statut **Non renseigné**.

**Par appareil** (via `api.verification.list`) — vérifications techniques, seule la plus récente par type est retenue :

| Item | Type | Calcul de l'échéance |
|------|------|----------------------|
| Vérification annuelle | `annuelle_interne` | date_realisation + 1 an |
| Vérification triennale | `triennale_externe` | date_realisation + 3 ans |

Si aucune vérification d'un type donné n'existe pour un appareil, un item **Non renseigné** est généré (`deadline: null`).

**Par appareil** (via `api.controleQualite.list`) — contrôles qualité :

Tous les CQ dont `statut !== 'realise'` sont inclus directement avec leur `date_echeance`. Les CQ marqués `realise` sont ignorés.

**Établissement** (via `api.etablissement.get(1)`, calcul dans `src/lib/etablissementEcheances.ts`) — 2 items, catégorie « Établissement » :

| Item | Échéance | Rappel (`alertMonths`) |
|------|----------|------------------------|
| Numéro d'enregistrement | `enregistrement_date_echeance` (saisie) | 6 mois avant |
| Inventaire IRSN | `irsn_date_echeance` (saisie ; pré-remplie et, si vide, enregistrée à `irsn_date_envoi` + 1 an) | 1 mois avant |

Le jour de l'échéance compte déjà comme dépassé : statut **Échu** (libellé propre à l'établissement, même valeur `en_retard`). Une échéance absente donne **Non renseigné**. Les mêmes items et statuts alimentent le tableau de bord (source « Établissement », Échéances prioritaires), le compteur « Actions » de la barre latérale et la cloche (items échus seulement). Un clic mène à `/etablissement`.

### Statut des items

Le statut de chaque item est calculé par `statusFromDate(deadline, alertMonths = 3)` avec un seuil d'alerte uniforme de **3 mois** pour tous les types (y compris les formations, même si leur onglet Habilitation utilise 1 mois). La dosimétrie n'a pas d'échéance : une inscription n'est jamais « En retard » ni « À prévoir ».

| Valeur `deadline` | Statut retourné |
|-------------------|----------------|
| `null` | `non_applicable` → **Non renseigné** |
| date dépassée | `en_retard` → **En retard** |
| date dans ≤ 3 mois | `a_prevoir` → **À prévoir** |
| date dans > 3 mois | `valide` → non affiché |

> Les items **Valide** ne sont **jamais affichés** dans la page Actions : ils ne nécessitent pas d'action immédiate.

### Ordre de tri

Les items sont triés dans l'ordre suivant :

1. **Groupe** : En retard (0) → À prévoir (1) → Non renseigné (2)
2. **Deadline** croissante dans chaque groupe (la plus ancienne / la plus proche en premier). Les items sans deadline (`null`) se classent en dernier via le substitut `'9999-99-99'`.
3. **Label** alphabétique (locale `fr`) en cas d'égalité de deadline.

### Filtres disponibles

| Filtre | Critère |
|--------|---------|
| Tout | Tous les items affichés |
| En retard | `statusFromDate(deadline, 3) === 'en_retard'` |
| À venir | `statusFromDate(deadline, 3) === 'a_prevoir'` |
| Non renseigné | `statusFromDate(deadline, 3) === 'non_applicable'` |
| Formation | `categorie === 'formation'` |
| Contrôle | `categorie === 'controle'` |
| Visite méd. | `categorie === 'visite_med'` |
| Dosimétrie | `categorie === 'dosimetrie'` |
| Établissement | `categorie === 'etablissement'` |

Les filtres de catégorie incluent les items Non renseigné de la catégorie concernée.

### Navigation

Un clic sur une ligne navigue vers la fiche de l'entité correspondante :
- `cible.type === 'travailleur'` → `/travailleurs/:id`
- `cible.type === 'appareil'` → `/appareils/:id`
- `cible.type === 'etablissement'` → `/etablissement`

### Badge récapitulatif dans TravailleurFiche

La fiche d'un travailleur (`/travailleurs/:id`) affiche un badge d'habilitation global dans l'en-tête. Ce badge utilise la même logique frontend que la page Actions : `computeHabBadgeFromRaw` calcule le pire statut parmi les 5 items d'habilitation via `statusFromDate`. Il partage le cache React Query `['habilitationRaw', travailleurId]` avec l'onglet Habilitation, ce qui garantit un rafraîchissement immédiat après toute modification.

> **Différence avec `habilitation_compute` (backend)** : le badge frontend utilise des dates précises et des seuils d'alerte (alertMonths = 1 dans l'onglet, identique au format d'affichage par item), tandis que `habilitation_compute` applique une logique binaire (≤ N ans, présence/absence). Les deux systèmes coexistent : le backend pour la validation réglementaire formelle, le frontend pour l'affichage des urgences.

---

## Contrôles qualité — génération automatique

À l'insertion d'un contrôle qualité externe, un trigger SQL génère automatiquement trois contrôles qualité internes aux jalons J+90, J+180 et J+270 :

```sql
CREATE TRIGGER IF NOT EXISTS trg_generer_cq_internes
    AFTER INSERT ON controle_qualite
    WHEN NEW.type = 'externe'
    BEGIN
        -- Contrôle partiel à 3 mois (J+90)
        INSERT INTO controle_qualite
            (appareil_id, type, date_echeance, controle_externe_id, statut)
        VALUES
            (NEW.appareil_id, 'partiel_interne',
             date(NEW.date_echeance, '+3 months'), NEW.id, 'planifie');

        -- Contrôle complet à 6 mois (J+180)
        INSERT INTO controle_qualite
            (appareil_id, type, date_echeance, controle_externe_id, statut)
        VALUES
            (NEW.appareil_id, 'complet_interne',
             date(NEW.date_echeance, '+6 months'), NEW.id, 'planifie');

        -- Contrôle partiel à 9 mois (J+270)
        INSERT INTO controle_qualite
            (appareil_id, type, date_echeance, controle_externe_id, statut)
        VALUES
            (NEW.appareil_id, 'partiel_interne',
             date(NEW.date_echeance, '+9 months'), NEW.id, 'planifie');
    END;
```

Les trois contrôles internes sont créés automatiquement dans l'état `planifie` et chaînés au contrôle externe parent via `controle_externe_id`.

Règles de saisie (`verifier_creation`, `verifier_controle`, `verifier_modification` dans `commands/controle_qualite.rs`, miroir dans le mock `dev-data.ts`) :

- **exactement 3 internes par cycle** : seul un CQ externe se crée à la main (« Saisir CQ externe ») ; `controle_qualite_create` refuse un type interne ou un `controle_externe_id` ;
- **saisie d'un interne** : sur la fiche appareil, chaque interne du cycle courant a un bouton « Saisir la réalisation » (date de réalisation obligatoire, jamais future ; réalisé par ; résultat / observations). Un interne réalisé se corrige avec « Modifier » ou repasse en planifié avec « Annuler la réalisation » ;
- `controle_qualite_update` garde le type, l'appareil et le rattachement du contrôle ; « Réalisé » ⇔ date de réalisation renseignée ; « En retard » seulement si l'échéance est atteinte (≤ aujourd'hui, comme `statusFromDate`) ; les dates d'un externe ne se modifient pas (elles fixent les jalons des internes) ; un interne n'est jamais réalisé avant l'externe de son cycle (date de réalisation, à défaut échéance) ; la réalisation d'un interne en double hérité de l'ancien formulaire ne s'annule pas (il serait supprimé par le nettoyage des doublons) ;
- un contrôle est « réalisé » s'il a le statut `realise` **ou** une date de réalisation (front `isRealise` = backend `non_realise!`) ; le cycle courant est l'externe réalisé le plus récent (date de réalisation, à défaut échéance), un ancien externe « planifié » ne le masque pas ;
- import : fusion par id, externes d'abord ; une ligne dont l'id est pris par le même contrôle (même appareil, type et échéance, réalisations compatibles) n'est pas réimportée ; si un CQ externe du fichier est déjà en base, ses internes non réalisés ne sont pas importés (ils se rattacheraient à un autre externe), ses internes réalisés sont importés détachés ; une ligne dont l'id est pris par un autre contrôle (y compris un externe) est importée sous un nouvel id, au-delà de tous les ids de la base et du fichier (un externe réimporté garde ses internes, le cycle garde ses 3 internes) ; un interne resté détaché en base après la suppression de son externe est rattaché à nouveau à l'externe réimporté, sans copie (compté dans les contrôles importés) ; une ligne déjà importée sous un nouvel id n'est pas recopiée au réimport du même fichier (même appareil, type et échéance, réalisations compatibles, la même réalisation de préférence) ; réalisations compatibles : une ligne réalisée du fichier n'est jamais confondue avec une ligne planifiée en base (même sous le même id : elle est importée sous un nouvel id) ; une ligne planifiée du fichier est une version plus ancienne de la ligne en base ; un externe réalisé reste le même externe si sa date a été complétée ou corrigée d'un côté ; deux internes réalisés le sont le même jour ou l'un est sans date, ou l'une des dates est dans le futur ; échéance du fichier comparée sans les blancs autour ; une réalisation saisie sur l'autre poste est reportée sur la ligne de la base, avec les règles de la saisie (`verifier_controle`, `verifier_modification`) : date complétée ou corrigée d'une ligne « Réalisé » sans date ou datée dans le futur (statut « Réalisé », organisme complété s'il manque), interne planifié du cycle en base réalisé dans le fichier (statut, date, réalisé par, organisme ; observations de la base conservées, celles du fichier ajoutées à la suite — sauf si l'un des deux textes reprend l'autre en entier puis le complète (complété sur l'autre poste, casse ignorée, le mot suivant séparé par un blanc ou par une ponctuation qui n'est pas suivie d'une lettre ou d'un chiffre : « Écart 2,5 % » n'est pas la suite de « Écart 2 ») : le plus complet est gardé, sans doublon ; un texte qui en contient seulement un autre, « pas de fuite » / « fuite », ou qui commence seulement par les mêmes lettres, « fuites absentes » / « fuite », n'en est pas la suite —, la consigne de la migration 4 retirée) — l'interne planifié du cycle est cherché avant toute ligne déjà en base, sous l'id du fichier ou un autre (une copie détachée d'un import précédent ne le laisse pas en retard ; une copie détachée identique — même échéance, date, réalisé par, observations, organisme, blancs autour ignorés — est fondue dans l'interne du cycle une fois la réalisation reportée, jamais une ligne de la base qui est elle-même une ligne rattachée du fichier ; une ligne détachée du fichier sous cet id est la même copie revenue de l'autre poste, fondue aussi ; les internes rattachés du fichier sont traités avant les détachés : l'ordre du fichier ne change rien), même type et même jalon (échéances à 31 jours au plus : les deux formules du trigger), jamais un jalon qui a déjà un interne réalisé de ce type dans le cycle, sauf l'interne qui porte l'id de la ligne du fichier (un autre planifié d'un jalon réalisé reste tel quel, doublon hérité à saisir sur la fiche), l'id du fichier d'abord, et l'interne qui porte l'id d'une autre ligne du fichier revient à cette ligne-là si elle le réclamerait (même appareil, type, externe du fichier et jalon, et une réalisation qui s'y reporterait : une ligne sans date valide ne bloque pas une autre ligne) ; si elle ne peut pas l'être (date absente, future, avant l'externe, ordre des externes), la ligne de la base est signalée dans la fenêtre d'import (« Contrôle(s) à vérifier », à chaque import, une entrée par contrôle, l'appareil désigné par sa désignation suivie de son n° de série, sinon de son lieu d'utilisation, libellée à la fin de l'import : une ligne datée ensuite par une autre ligne du fichier n'est plus listée, une ligne « Réalisé » sans date ou datée dans le futur dont la date du fichier est refusée reste listée, une ligne supprimée par le nettoyage des doublons est remplacée par l'interne non réalisé qui reste à son jalon) et un interne réalisé du fichier est importé détaché (une seule fois) ; un interne détaché du fichier (copie d'un import précédent sur l'autre poste) daté le même jour qu'un interne d'un cycle en base de même appareil, type et échéance est ce contrôle : pas de copie (une seule ligne détachée du fichier par interne de la base : deux lignes détachées ne se fondent pas en une ; si plusieurs lignes détachées du fichier datées du même jour peuvent être ce contrôle, il revient à celle qui porte la même réalisation — réalisé par, observations, organisme —, quel que soit l'ordre du fichier, les autres sont importées détachées ; de même pour une copie détachée en base laissée par un import précédent) ; une ligne de la base, ou créée par l'import en cours, n'est reconnue qu'une fois par import ; un externe planifié laissé en base à côté d'un externe réalisé importé de même appareil et même échéance est signalé dans la fenêtre d'import (« Contrôle(s) externe(s) en double », à supprimer depuis la fiche de l'appareil ; une entrée par externe planifié, date blanche Unicode = absente) ; l'interne rattaché à nouveau garde son statut (pas de normalisation, décision H3) ; un interne n'est jamais rattaché à l'id de fichier d'un externe non importé (ligne refusée) : planifié ignoré, réalisé détaché ; un appareil du fichier est le même que l'appareil de même id en base s'il a le même horodatage de création (fiche copiée d'un poste à l'autre : l'export le contient et l'import le reprend ; renommée ou complétée depuis, c'est le même appareil) ; sinon si leurs numéros de série (renseignés des deux côtés) sont égaux ; numéro renseigné d'un seul côté : même désignation et même marque et même modèle (renseignés) ; aucun numéro : même désignation, et même marque et même modèle (égaux, ou absents des deux côtés) ; numéro absent d'un côté ou des deux : aussi même établissement, même lieu d'utilisation et même année de mise en service (deux valeurs renseignées différentes refusent l'appareil ; un champ renseigné d'un seul côté, complété depuis sur un poste, ne compte pas ; il faut toujours un lieu d'utilisation ou une année de mise en service renseignés et égaux des deux côtés : deux appareils de même modèle sans lieu ni année ne sont jamais confondus ; en revanche deux appareils jumeaux sans numéro de série — même désignation, marque, modèle, établissement, lieu et année — sont confondus : saisir leur numéro de série sur les deux postes avant l'import) — un appareil renommé ou déplacé sur un poste, ou deux appareils de même marque et modèle, ne sont pas reconnus ; établissements : les ids sont propres à chaque poste ; décision utilisateur du 08/12/2026 : un établissement du fichier est celui de la base de même dénomination (casse et blancs ignorés, SIRET non contradictoire) ; sinon l'import le DEMANDE, établissement par établissement, même quand le poste n'en a qu'un (étape « Établissements » avant les différences) : « Fusionner dans » un établissement de ce poste choisi dans la liste, ou « Créer une nouvelle entreprise » sous une dénomination choisie (pré-remplie avec celle du fichier, unique sur le poste, casse et blancs ignorés) ; aucun choix par défaut et jamais de fusion silencieuse entre deux noms différents (même SIRET sous un autre nom, ou même nom sous un autre SIRET : seulement indiqué) ; l'analyse (`data_import_analyser`, avec les choix `rattachements`) n'écrit rien, le Rust revalide les choix à l'import (ligne connue et choisie une fois, établissement de fusion présent, dénomination non vide et libre, ni fusion et création à la fois, `MAX_ETABLISSEMENTS` après import) et refuse tout l'import sans rien écrire sinon, ou si un établissement reste à placer ; annuler n'écrit rien ; les anciens formats (PCREXP01/02/03, données 2 à 4) suivent la même règle, sans perte ; un établissement créé l'est sous son id s'il est libre, sinon sous un nouvel id, sans chemin de K-bis (les documents ne sont pas exportés) — dénomination absente ou vide : à placer de même, proposé sous « Établissement importé (sans dénomination) » ; dénomination vide : créé sous « Établissement importé (sans dénomination) », ses travailleurs et appareils importés (pour l'appariement, une dénomination vide, dans le fichier ou en base, vaut ce nom : réimporter le même fichier retrouve l'établissement créé, sans doublon ; un nom vide, ou ce nom par défaut — fichier réexporté depuis un autre poste —, n'est retrouvé que parmi les établissements présents avant l'import et pas encore reconnus : deux établissements sans nom du même fichier restent deux, même après un aller-retour d'export ; un établissement de la base dont le SIRET est celui d'une autre ligne du fichier revient à cette ligne, jamais à une ligne sans nom et sans SIRET ; ce nom par défaut n'est jamais proposé à la place de la dénomination de ce poste) ; avant l'import, `data_import_analyser` (lecture seule, même appariement, première ligne de chaque id) liste pour chaque établissement de la base reconnu les champs administratifs, le numéro d'enregistrement et l'inventaire IRSN (en bloc) qui diffèrent : valeur actuelle gardée par défaut, valeur importée si l'utilisateur la choisit (`choixEtablissement`, par id de la base), champ vide sur le poste complété sans question, valeur invalide jamais reprise (statut juridique hors de la liste de la fiche compris), valeurs normalisées comme la fiche (téléphone « 06 12 34 56 78 », e-mail en minuscules, SIRET et code postal sans espaces : une même valeur sous une autre forme n'est pas une différence), documents joints jamais modifiés ; les différences affichées et l'appariement de l'analyse (`appariementVu`, obligatoire : par ligne du fichier, établissement reconnu avec ses valeurs, rattaché à un établissement de la base ou à une ligne créée, nouveau ou refusé) sont renvoyés à la confirmation (`conflitsVus`) : si l'établissement a changé entre-temps, si un établissement reconnu a été modifié, même sans différence affichée, si une ligne vue comme nouvelle est désormais reconnue ou rattachée (ou l'inverse), ou n'est plus reconnu (SIRET ou nom modifié, établissement supprimé ou ajouté), l'import est refusé sans rien écrire (message : les établissements de ce poste ont été modifiés depuis l'analyse du fichier) et la fenêtre revient au formulaire (fichier et code conservés) pour relancer l'analyse ; l'appariement vu comprend aussi les valeurs du fichier pour chaque établissement reconnu (un autre fichier est refusé de même), et une valeur importée choisie sans les différences vues (`conflitsVus` absent) est refusée ; un fichier de plus de 1000 établissements est refusé ; un texte importé (dénomination, adresse, ville) de plus de 500 caractères ou contenant un caractère de contrôle n'est pas repris ; un établissement de la base n'est complété que par la première ligne du fichier qui lui correspond, les suivantes y sont seulement rattachées ; travailleurs : un travailleur du fichier est celui de la base de même id s'il a le même horodatage de création (fiche copiée, l'import le reprend), ou le même nom et le même prénom (casse et blancs ignorés), la même date de naissance quand elle est renseignée des deux côtés et aucun identifiant personnel (voir ci-après) renseigné des deux côtés et différent (deux homonymes), ou (nom ou prénom corrigé sur un poste, fiche d'un ancien fichier) la même date de naissance et le même nom ou le même prénom, avec un identifiant personnel (n° de sécurité sociale, ADELI/RPPS, n° de suivi médical, n° de porteur de dosimètre ; seuls chiffres et lettres comptent, casse ignorée, et ils doivent être égaux, avec deux seules exceptions de forme exacte : un n° de sécurité sociale de 13 caractères — chiffres, département 2A/2B (7e et 8e caractères) — et le même suivi de sa clé de 2 chiffres sont égaux ; un n° ADELI, 9 caractères — chiffres, département 2A/2B en tête —, et un n° RPPS, 11 chiffres, ne sont ni égaux ni contradictoires ; toute autre différence — longueurs 10 et 11, préfixe « NIR » d'une ancienne saisie, deux clés différentes — contredit) renseigné et égal des deux côtés et aucun renseigné des deux côtés et différent — une date de naissance et un prénom (ou un nom) communs ne suffisent pas : jumeaux, homonymes ; un nom corrigé sans aucun identifiant personnel commun n'est pas reconnu : signalé non rattaché, saisir le même identifiant sur les deux postes puis réimporter ; compétences du référentiel : voir « Import » dans la section Compétences ci-dessous (même libellé et même type, compétence d'installation intacte, nouvel id, type d'un ancien export déduit des validations ; portée et durées invalides du fichier traitées comme absentes), les compétences des travailleurs et des appareils du fichier rattachées à la compétence correspondante (une compétence renommée sur un seul poste est ajoutée) ; habilitation (une par travailleur) : celle du travailleur en base est complétée, la date la plus récente des deux postes pour chaque item, seulement une date du fichier valide (jour du calendrier, jamais dans le futur ; une date invalide ou future ne remplace jamais celle de la base) (la visite médicale avec sa péremption et sa durée, reprises seulement si elles sont valides — péremption pas avant la visite, durée de 1 à 120 mois — ; une habilitation seulement complétée n'est pas comptée comme ajoutée mais comme mise à jour, annoncée dans la fenêtre d'import) ; vérifications : une vérification de la base (présente avant l'import) de même appareil, type et jour de réalisation est la même (pas de copie ; réalisé par, organisme et observations complétés s'ils manquent, ou remplacés par le texte du fichier qui les prolonge), chaque vérification de la base n'est reconnue qu'une fois, quel que soit l'ordre du fichier : d'abord par la ligne de même horodatage de création (même appareil, quels que soient le type et le jour : la même fiche, exporté et repris par l'import), seulement si cet horodatage ne désigne qu'une ligne de l'appareil dans la base et une dans le fichier (un ancien import a donné le même horodatage à toutes ses lignes : il ne prouve alors rien) — date, type ou textes corrigés sur un poste : elle reste une seule vérification ; aucun horodatage de modification ne dit quelle date est la bonne : la plus ancienne des deux dates valides (jour du calendrier, jamais dans le futur) est retenue, l'échéance suivante n'est donc jamais repoussée par une faute de frappe sur l'un des postes, et une date invalide du fichier ne remplace jamais celle de la base (une date avancée à juste titre sur un poste se corrige sur les deux postes) ; le type reste celui de la base (l'import ne change jamais le type, donc jamais l'échéance d'un autre type), des textes absents sont complétés si aucun texte ne contredit ceux de la base, sinon les textes de la base sont gardés et ceux du fichier ajoutés à la suite des observations (note « Autre saisie de cette vérification », sur une ligne, une seule fois, jamais tronquée : non ajoutée si les observations dépasseraient 2 000 caractères ; les notes d'import — « Autre saisie… », « Réalisé par (saisi sur ce poste avant l'import de la grille) » — sont propres à chaque poste : jamais comparées ni recopiées d'un poste à l'autre — une vérification nouvelle sur ce poste est importée sans elles ; des observations complétées par le texte du fichier qui dépasseraient 2 000 caractères avec les notes de ce poste ne sont pas complétées et la vérification est signalée —, corrigées ou retirées par « Modifier », grille comprise), et elle est signalée dans la fenêtre d'import seulement quand l'import vient d'ajouter la note ou n'a pas pu l'ajouter (déjà notée : plus signalée) (« Vérification(s) à vérifier », une entrée par vérification, même si deux libellés sont identiques, l'appareil désigné par sa désignation suivie de son n° de série, sinon de son lieu d'utilisation) —, sinon seulement par une ligne du même jour dont les textes (réalisé par, organisme, observations) ne la contredisent pas (égaux, absents d'un côté, ou l'un prolonge l'autre, blancs réduits), appariées au plus grand nombre, puis au plus grand nombre de mêmes textes, puis de même id (une paire de mêmes textes n'est jamais défaite pour un même id ; aucune ligne n'est privée de sa seule vérification compatible ; l'ordre du fichier ne change pas le résultat : lignes triées par id puis par contenu ; au-delà de 200 lignes d'un même jour, base encombrée de doublons, appariement glouton par préférence décroissante puis chemins augmentants (parcours itératif, arrêté dès que toutes les lignes ou toutes les vérifications du jour sont reconnues ; une ligne déplacée retrouve de préférence une vérification de mêmes textes), plus rapide que l'appariement optimal sans perdre de paire : toujours le plus grand nombre de lignes reconnues, aucune vérification importée en double) ; une ligne qui contredit toutes les vérifications du jour est importée à part : deux vérifications le même jour (contrôle et contre-contrôle) sont deux lignes, les notes de l'une ne complètent jamais l'autre ; compétences d'un travailleur (par appareil ou générales) : déjà en base, la validation la plus récente est gardée (date du fichier valide et passée, statut 0 / 1 et péremption valides, sinon la ligne de la base est gardée) ; les lignes liées à une compétence du fichier refusée (libellé absent) ne sont pas importées (son id peut désigner une autre compétence en base) ; les habilitations, compétences et affectations d'un travailleur absent de la liste du fichier ne sont pas importées (elles compléteraient la fiche de la personne qui porte ce numéro en base) ; vérifications, compétences et affectations dont l'id est pris par une autre ligne sont importées sous un nouvel id ; sinon (autre personne sous ce numéro, ou travailleur refusé) ses habilitations, compétences et affectations ne sont pas importées et la fenêtre d'import le signale (« Travailleur(s) non rattaché(s) », nombre de lignes non importées) ; travailleurs et appareils du fichier sont rattachés à l'établissement correspondant (un établissement renommé sur un poste est placé par l'utilisateur à l'import : « Fusionner dans » l'établissement d'origine garde ses travailleurs et appareils reconnus) ; sinon, ou si l'appareil du fichier est refusé (donnée invalide), ses CQ, vérifications, compétences et affectations ne sont pas importés et la fenêtre d'import le signale (« Appareil(s) non rattaché(s) », nombre de lignes non importées) ; un appareil nouveau pour ce poste (id libre ou absent) dont le numéro de série est déjà attribué à un autre appareil du poste, de n'importe quel établissement ou ajouté plus haut par le même fichier (casse et blancs autour ignorés, comme la saisie ; décision 8 du lot T), n'est pas importé, ni ses lignes liées, et la fenêtre d'import le signale (« Appareil(s) non importé(s), numéro de série déjà attribué ») ;
- **import d'un fichier non fiable** (modifié ou fabriqué) : refusé avant toute écriture si un id dépasse 2^53 ou si plus de 50 lignes d'une même liste portent le même id (un export réel n'en a qu'une ; message sans aucune donnée du fichier) ; un appareil dont le fichier contient plus de 500 vérifications de même type le même jour n'a aucune de ses vérifications importée, plus de 50 contrôles qualité de même type et même échéance ou plus de 2 000 contrôles qualité : aucun de ses contrôles importé — le reste du fichier est importé et l'appareil est signalé (« Appareil(s) aux contrôles ou vérifications trop nombreux ») ; les lignes liées à un travailleur, un appareil ou une compétence absent de la liste du fichier, ou à une compétence refusée, ne sont pas importées (l'id peut désigner une autre fiche en base) et leur nombre est annoncé (« ligne(s) du fichier non importée(s) ») ; une date d'habilitation ou de compétence du fichier refusée (invalide, ou future alors qu'une autre date est en base, ou visite avec péremption / durée invalide) et différente de celle de la base est signalée (« Date(s) non reprise(s) », prénom et nom du travailleur) ; une nouvelle habilitation ou compétence est importée avec ses seules valeurs valides (date AAAA-MM-JJ, future permise comme à la saisie ; péremption pas avant la visite ; durée 1 à 120 mois ; statut 0 / 1, sinon non validée), une valeur invalide laissée vide et le travailleur signalé de même ; un contrôle importé dont la date de réalisation n'est pas une date (« 15/03/2025 ») reste tel quel et est listé dans « Contrôle(s) à vérifier » ; les lignes de la base et du fichier sont indexées une fois (temps et mémoire bornés) ; les requêtes SQL de l'import sont constantes (jamais construites à partir du fichier).
- **statut ⇔ date des données héritées** (`normaliser_statuts_cq`, migration 4 et fin d'import ; miroir `normaliserStatutsCqMock` au chargement du store du mock) : date de réalisation passée (une vraie date AAAA-MM-JJ ; un texte comme « 15/03/2025 » ou « 2024 à voir » ne vaut jamais réalisation : laissé tel quel, listé) sans le statut → « Réalisé » ; « En retard » avant l'échéance → « Planifié » ; « Réalisé » sans date d'un interne du cycle courant, dont l'échéance est celle qu'a produite le trigger (partiel +3 / +9 mois, complet +6 mois ; formule actuelle bornée au dernier jour du mois, ou ancienne non bornée) et dont le jalon n'est occupé par aucun autre interne du même type (réalisé daté ou non réalisé) → « Planifié » (la réalisation se saisit à nouveau ; le cycle garde au plus 3 internes à saisir), avec en observation « Ancienne saisie « Réalisé » sans date de réalisation : saisir la date de réalisation. » si elles sont vides (l'interne reste ainsi conservé, détaché, si son externe est supprimé). Laissés tels quels (décision H3 : conservés « Réalisé », ni suppression ni changement de statut automatique) : « Réalisé » sans date d'un CQ externe, d'un interne détaché, d'un ancien cycle, hors jalon ou dont le jalon est déjà occupé, ou dont le passage en planifié ferait supprimer une ligne du même cycle par le nettoyage des doublons ; date de réalisation future. En fin d'import, seules les lignes importées sont normalisées ;
- **dates à compléter / à vérifier (H3)** : un CQ « Réalisé » sans date de réalisation affiche « Date à compléter », un CQ dont la date de réalisation est dans le futur « Date à vérifier » (fiche appareil : cycle courant sur la carte, cycles clos et contrôles détachés dans l'onglet « Historique »). Bouton « Compléter la date » / « Corriger la date » → modale « Saisir la réalisation » (date vide, jamais future, jamais avant l'externe de son cycle). Pour un CQ externe la modale ne propose que la date ; exception à l'immutabilité de ses dates : `verifier_modification` accepte de **compléter une date absente ou de corriger une date future**, à échéance inchangée (les jalons des internes restent calculés sur l'échéance), sans suivre un interne déjà réalisé du cycle, et sans changer la place qu'a l'externe, par son échéance, parmi les externes réalisés de l'appareil (sinon un autre cycle deviendrait le cycle courant ; une date future tapée par erreur se corrige donc vers la place de l'échéance) ; une date valide ne change plus, et un externe « Réalisé » ne repasse jamais « Planifié » ou « En retard ». Une ligne « Réalisé » sans date ne propose pas « Annuler la réalisation » et le backend refuse de la repasser planifiée (elle reste réalisée) ; à la saisie de la réalisation, la consigne de la migration 4 ne reste pas en observation (`observations_enregistrees`). Ces lignes ne sont jamais « en retard » et ne comptent ni dans le tableau de bord, ni dans la page Actions, ni dans le compteur de la barre latérale : le signalement reste sur la fiche appareil ;
- **suppression d'un CQ externe** : bouton « Supprimer » sur la bannière du cycle courant et sur chaque CQ externe de l'onglet « Historique » (fiche appareil). Confirmation en ligne annonçant les conséquences : internes non réalisés et vierges du cycle supprimés, internes réalisés — ou non réalisés mais renseignés (réalisé par, organisme, observations) — conservés sans rattachement (« (détaché) » dans l'onglet « Historique », où un contrôle détaché non réalisé peut être supprimé après confirmation ; « vierge » = champs vides ou uniquement des blancs, espaces, tabulations ou retours à la ligne), et, pour le cycle courant, l'externe précédent qui redevient la référence (ses internes non réalisés comptent à nouveau dans les alertes). `controle_qualite_delete` → `verifier_suppression` (un interne rattaché à un CQ externe de son appareil, ou réalisé, ne se supprime jamais) puis `supprimer_controle_qualite` (transaction). Une date de réalisation faite de blancs (Unicode compris) compte comme absente partout (front `dateVide` / `dateSaisie`, Rust `date_vide` / `jour_saisi`, SQL `date_vide!` / `non_realise!` / `date_effective!`) ; la migration 4 et la fin d'import l'enregistrent NULL (blancs Unicode compris), statut inchangé, et enregistrent sans les blancs autour une date de réalisation ou une échéance qui en a ; une échéance se compare au jour (« AAAA-MM-JJTHH:MM:SS » héritée = même échéance) ;
- tableau de bord et page Actions : libellé avec le jalon du cycle (« Contrôle qualité partiel interne (3 mois) », « … complet interne (6 mois) », « … partiel interne (9 mois) »), seuil « À prévoir » de 3 mois.

## Appareils : contrôles et maintenances (lot H)

Source unique : `src/lib/appareilEcheances.ts` (tableau de bord, Actions, barre latérale, cloche, liste et fiche appareil).

- **VT interne** : dernière + 1 an ; sans VT interne, date de mise en service + 1 an. Rappel par défaut 1 mois.
- **VT externe** : dernière + 3 ans ; à défaut, mise en service + 3 ans. Rappel par défaut 3 mois.
- **Contrôle qualité en chaîne** (cycle courant) : 1ᵉʳ interne = CQ externe + 3 mois ; chaque interne suivant = réalisation du précédent + 3 mois (précédent non réalisé : dernière réalisation + 3 × k mois, sans dérive de fin de mois) ; même échéance sur la fiche, les Actions, la modale de saisie et l'historique ; CQ externe suivant = réalisation de l'interne à 9 mois + 3 mois, à défaut CQ externe + 12 mois. Sans aucun CQ : 1ᵉʳ CQ externe = mise en service + 12 mois, ou « Non renseigné » sans date de mise en service (comme les VT). Rappel par défaut 2 mois.
- Les délais de rappel se règlent par établissement (page Établissement, « Rappels des appareils » ; de 1 mois à la périodicité du contrôle, borne vérifiée aussi par le backend et à l'import) et sont exportés / importés comme les délais d'alerte (H11).
- **Statut de l'appareil** : VT interne, VT externe, chaîne CQ (CQ externe suivant compris) et éléments « À réaliser » ouverts. Les pannes, préventives et rapports manquants n'ont aucun effet.
- **Priorité du statut global** (`statutAppareil` / `prioriteEcheances`, décision du 07/12/2026), de la plus forte à la plus faible ; même règle sur la fiche (en-tête) et le tableau de bord (« Parc d'appareils ») ; la liste des appareils applique la même priorité à chaque colonne (VT : VT interne et externe ; CQ : chaîne CQ), sans les éléments « À réaliser » (badge « AR » à part), et y compte toute échéance non renseignée comme « À compléter » :
  1. **En retard** : une échéance est dépassée.
  2. **À prévoir** : une échéance entre dans sa fenêtre de rappel, ou un élément « À réaliser » est ouvert.
  3. **À compléter** (`incomplet`, gris) : une échéance ne peut pas être calculée, c'est-à-dire une VT ou le CQ externe jamais saisis **sans date de mise en service** (« Non renseigné »), ou un CQ interne dont la date reste à compléter, ou aucune échéance CQ (comme la colonne CQ de la liste, cycle 1 de la revue UI/UX du lot R). C'est le cas « jamais fait » sans date connue : il passe avant « À venir », car il faut d'abord compléter la fiche.
  4. **À venir** (`a_venir`, pastille d'information, jamais verte) : au moins un élément suivi n'a **jamais été réalisé** et rien n'est dû (échéance lointaine). Éléments suivis : VT interne, VT externe (aucune VT de ce type avec une date lisible), CQ externe (aucun externe réalisé), CQ interne partiel et CQ interne complet (aucun CQ réalisé de ce type, tous cycles confondus). Info-bulle : « Jamais réalisé : … ».
  5. **À jour** (`valide`) : chaque élément suivi a été réalisé au moins une fois et rien n'est dû.
  « À venir » ne change ni les échéances, ni les statuts des échéances, ni la page Actions : sur le tableau de bord, l'ancien « À jour » se répartit seulement entre « À jour », « À venir » et « À compléter » (totaux égaux). Même libellé « À jour » partout pour le statut global ; « Valide » reste le badge d'un élément fait dont l'échéance suivante est lointaine.
- **Éléments « À réaliser » (AR)** de la dernière VT interne saisie avec la grille : action « À réaliser : <libellé> — <appareil> », « À prévoir » (orange), catégorie Vérification ; tableau de bord et compteur de la barre latérale, jamais la cloche. Clos par « Marquer comme fait » (date ni future ni avant la vérification, commentaire facultatif) ou par la VT interne suivante (un élément clos ne peut plus être marqué fait). Modifier la date de la grille au-delà d'un « fait le » conservé est refusé.
- **Historique des contrôles (lot R, décisions du 07/12/2026)** : page « Historique » (barre latérale, lecture seule) et onglet « Historique » de la fiche (à droite de « Maintenances », lignes modifiables comme sur les cartes). CQ, VT et maintenances (pannes, préventives) avec leurs rapports PDF, sans limite d'âge ; une section repliable par appareil, entrées de la plus récente à la plus ancienne sous un titre par année, filtres par type (et sous-type) et par période, export PDF filtré (données d'appareils et de contrôles seulement, aucun texte libre ni donnée de travailleur). Les contrôles à venir du cycle CQ en cours n'y figurent pas. Les cartes de la fiche ne montrent que la dernière VT interne, la dernière VT externe, le cycle CQ courant, la dernière panne et la dernière préventive, avec « Voir tout l'historique » ; statut, échéances et « À réaliser » restent calculés sur toutes les données. Purement informatif : sans effet sur aucun statut.
- **« À venir »** : un élément pas encore fait dont l'échéance est hors de la fenêtre d'alerte (CQ interne planifié, VT jamais faite comptée depuis la mise en service) affiche « À venir » (pastille d'information) au lieu de « Valide » ; affichage seulement (statuts, compteurs, Actions inchangés).
- **Rapport manquant** : VT en saisie simple, contrôle qualité réalisé, panne ou préventive sans PDF → action « Rapport manquant : … » (sans effet sur le statut).
- **Grille de VT interne** : tout est obligatoire ; date du jour par défaut ; salle préremplie par le lieu d'utilisation ; détecteur et réglages repris de la VT interne précédente ; 4 débits de dose en µSv/h ; 8 items cotés C / NC / AR ; pas de brouillon. Export PDF (en-tête et logo de l'établissement, bloc Signatures vide), enregistré seulement là où l'utilisateur le choisit (`VT_interne_<appareil>_AAAA-MM-JJ.pdf`).
- **Pannes** : type (suggestions de tous les appareils, sans doublon de casse ni de blancs, ordre alphabétique), date, constat, bon d'intervention PDF facultatif. **Préventives** : date, constat et intervenant / société facultatifs, rapport PDF facultatif.
- Dates jamais dans le futur ; une VT interne par appareil et par jour (import compris : une VT interne du fichier tombant sur un jour déjà pris est rattachée à celle du poste : textes compatibles complétés, textes contradictoires gardés ici et ceux du fichier ajoutés aux observations, signalée ; une note ajoutée aux observations par l'import — autre saisie, ancien « Réalisé par » remplacé par l'intervenant d'une grille — l'est une seule fois, sans les notes d'un import précédent recopiées depuis l'autre poste (échanger les sauvegardes dans les deux sens ne fait jamais grossir les observations), dans la limite de 2000 caractères de la saisie (note raccourcie par « … », ou non ajoutée s'il ne reste presque plus de place : vérification signalée) ; les observations d'une VT à grille sont affichées dans l'historique ; la grille d'une VT reconnue par son horodatage reste rattachée à cette VT, jamais à une autre du même jour ; si cette VT n'est plus une VT interne ici ou a déjà sa grille, la grille n'est pas importée et elle est signalée « Grille(s) de vérification technique interne non importée(s) ») ; plusieurs pannes par jour permises.
- Sauvegarde (format `PCREXP03`, lot S) : tous les documents sont inclus, sans limite de taille totale ; seul un document de plus de 50 Mo (la limite d'un document ajouté) n'est pas exporté (signalé document par document : nom, élément, taille — en Mo, Ko ou octets ; liste affichée seulement, jamais écrite) ; la sauvegarde des données n'échoue jamais pour cette raison. Un document devenu illisible pendant l'export est compté parmi les documents manquants. Le poste qui importe doit avoir la même version ou plus récente (une 1.7 refuse avec « version plus récente », sans rien modifier). Import : une date de mise en service du fichier non reprise (date ou année différente ici, ou date du fichier invalide : future ou avant 1950) est signalée, un appareil par entrée (désignation suivie du n° de série, sinon du lieu). Toute ligne créée par l'import (travailleur, habilitation, appareil, vérification, contrôle qualité, panne, maintenance, document, évaluation, formation) est tracée « CREATION » dans le journal d'accès (identifiants seulement).
- Supprimer un appareil liste ce qui sera supprimé (VT, CQ, pannes, préventives, PDF, affectations, formations).

## Formation aux appareils (lot G)

Les compétences par appareil (référentiel, validations, péremptions) sont remplacées par **une date de formation permanente par couple (travailleur, appareil)** (table `formation_appareil`, migration 9 ; anciennes tables supprimées sans conversion, décision de l'utilisateur du 05/12/2026).

- **Statut** : un appareil assigné sans date est **« À former »**, sinon **« Formé le JJ/MM/AAAA »**. Pas d'échéance ni de renouvellement : jamais « En retard » ni « À prévoir ». Un travailleur sans appareil n'a aucune formation exigée.
- **Habilitation** : `formations_ok` (formation.rs) est faux dès qu'un appareil assigné est « À former » → habilitation « Partielle » (avec l'évaluation, critère `competences_ok`).
- **Où apparaît « À former »** : page Actions (« À former : <désignation> », filtre « Formation appareils », sans échéance), tableau de bord (source « Compétences », comptée « non renseigné ») et compteur de la barre latérale. **Jamais dans la cloche** (pas d'échéance). Les actions d'évaluation (« Non évalué », « Évaluation à compléter ») ont leur propre filtre « Évaluations ».
- **Saisie** : date JJ/MM/AAAA, date du jour par défaut, obligatoire, jamais dans le futur (contrôlée aussi par le backend). Une nouvelle saisie remplace la date. Depuis l'onglet Habilitation (carte « Appareils et formation » : « Saisir la formation », « Modifier », « Effacer » avec confirmation sur place) ou depuis la fiche appareil (carte « Travailleurs affectés », saisie groupée : plusieurs travailleurs cochés, une date ; tout ou rien). Saisir une formation pour un appareil non assigné l'assigne au travailleur.
- **Retrait / suppression** : retirer l'appareil au travailleur garde la date (retrouvée s'il est réassigné). Supprimer le travailleur ou l'appareil supprime ses formations ; la confirmation de suppression de l'appareil annonce leur nombre (`formation_count_for_appareil`).
- **Journal** : saisie, modification et effacement écrits dans `journal_acces` (identifiants seulement, jamais de nom ni de date).
- **Sauvegarde chiffrée** : liste `formations_appareils`. Formation absente du poste → importée ; même date → ignorée ; date différente → étape « Valeurs différentes » (table « Formations aux appareils », la date du poste est gardée par défaut ; choix refusé si les dates ont changé depuis l'analyse, même quand aucune date du fichier n'est choisie ; les dates futures sont écartées par rapport au jour de l'analyse, renvoyé à la confirmation : une confirmation après minuit voit les mêmes différences). Format de sauvegarde v3 (une version antérieure de PCR Manager refuse le fichier au lieu d'ignorer les formations ; les fichiers v2 restent lus, anciennes compétences ignorées). Une ligne dont le travailleur ou l'appareil n'est pas rattaché n'est pas importée ; une date absente, invalide ou future, ou un couple en double dans le fichier, est comptée « non importée ».

## Évaluation des compétences (lot F)

Grille fixe de 14 items en 3 sections (`src/lib/evaluationGrille.ts`, même grille côté Rust dans `commands/evaluation.rs`), cotés **A** (acquis), **E** (en cours), **N** (non acquis), **NV** (non vu). La grille s'applique à toutes les fonctions. Décisions de l'utilisateur (05/12/2026) :

- **Rédaction** : bouton « Rédiger une évaluation » sur la page **Évaluations** (choix du travailleur) et dans l'onglet Habilitation (travailleur présélectionné). Date du jour par défaut, modifiable (JJ/MM/AAAA, jamais dans le futur). Deux évaluations du même travailleur à la même date sont refusées. Aucun champ supplémentaire.
- **Brouillon** : « Enregistrer en brouillon » garde une évaluation incomplète (une évaluation terminée exige les 14 cotations) ; affiché « Brouillon », compté nulle part, sans PDF.
- **Résultat** (dernière évaluation terminée) : « Habilité au poste » (tous les items A), « Non habilité au poste : n items à acquérir », ou « Non évalué » (aucune évaluation terminée).
- **Exigence** : tout travailleur ayant au moins un appareil. « Évaluation à compléter » et « Non évalué » apparaissent dans Actions, au tableau de bord et dans le compteur du menu, pas dans la cloche.
- **Historique** (onglet Habilitation) : dernier résultat, bouton, liste (voir / modifier / supprimer / PDF). Modification et suppression (confirmation dans la ligne) sont journalisées dans `journal_acces`.
- **PDF** : construit localement par jsPDF (`src/lib/pdf/gridPdf.ts`, réutilisable ; `evaluationPdf.ts`), sans aucun appel réseau. En-tête : logo de l'établissement s'il existe (aucun sinon), dénomination, adresse, CP ville. Titre « Certificat d'habilitation au poste de travail — <fonction> ». Bloc « Validations » vide (Travailleur / Formateur / Cardiologue référent). Jamais le n° de sécurité sociale. Enregistré uniquement par une boîte d'enregistrement (`evaluation_pdf_enregistrer`), nom par défaut `Evaluation_NOM_Prenom_AAAA-MM-JJ.pdf`, non ouvert ensuite (message « PDF enregistré ») ; session revérifiée avant l'écriture ; export journalisé (`journal_acces` : LECTURE de `evaluation_pdf`, sans donnée).
- **Logo** (fiche établissement) : PNG ou JPEG, 512 Ko et 4000 × 4000 pixels au plus (dimensions lues dans l'en-tête), type vérifié sur le contenu, stocké dans la base chiffrée et dans la sauvegarde.
- **Sauvegarde** : les évaluations sont exportées et importées. Clé (travailleur, date) : absente → ajoutée ; identique → ignorée ; différente → ligne de l'étape « conflits », la version de ce poste gardée par défaut.  Une évaluation terminée du fichier qui ne cote pas tous les items de la grille n'est pas importée (comptée « non importée ») ; une évaluation d'une autre grille ou avec un item hors grille (même en brouillon) n'est pas importée non plus ; pour un même (travailleur, date), seule la première ligne valide du fichier est prise, à l'analyse des conflits comme à l'import. Une évaluation ajoutée par l'import est journalisée (`CREATION`), comme le logo repris (`MODIFICATION`, `etablissement_logo`). Une compétence d'un très ancien export (sans `propre_appareil`) dont la validation générale est la plus récente était générale : elle n'est pas importée.
- **Délais d'alerte (H11)** : les délais globaux sont exportés ; un délai global différent passe dans l'étape « conflits ». Les délais par travailleur ne sont repris du fichier que si ce poste n'en a pas, sans question. Les délais de dosimétrie sont ignorés.

## Plusieurs établissements (lot T)

- Une seule base chiffrée et un seul code pour tous les établissements (décision utilisateur du 08/12/2026). Un travailleur ou un appareil appartient à un seul établissement, jamais déplacé ni partagé.
- **Établissement actif** : choisi dans le sélecteur de la barre latérale (visible dès qu'il y en a deux) ; seul son identifiant est retenu entre deux lancements (stockage local de la fenêtre, donnée non sensible). Absent ou supprimé : le premier créé. Changer d'établissement ramène à la racine de la rubrique (une fiche de l'autre établissement n'a plus de sens) ; une saisie en cours demande d'abord confirmation.
- Toutes les pages, compteurs, rappels (cloche), actions et l'historique (et son PDF) ne montrent que l'établissement actif. Une fiche d'un autre établissement ouverte par son adresse n'affiche rien et propose de passer sur son établissement.
- **Délais d'alerte par défaut** propres à chaque établissement ; « Tous les travailleurs » ne réinitialise que ceux de l'établissement actif. Un nouvel établissement part des valeurs du modèle.
- **Création** : « Nouvel établissement… » (dénomination obligatoire, unique sans tenir compte de la casse ; 1000 au plus). Deux homonymes déjà présents (import) restent modifiables.
- **Suppression** (fiche de l'établissement) : dénomination tapée exactement (« SUPPRIMER » s'il n'a pas de nom), vérifiée aussi côté Rust ; efface toutes ses données et ses documents. Le dernier établissement ne se supprime jamais (décision utilisateur du 08/12/2026) : la réinitialisation de l'application sert à tout effacer.
- **Numéro de série** : unique sur tout le poste ; un doublon dans un autre établissement est signalé sans citer l'appareil.
- **Sauvegardes** : tous les établissements ensemble (format de données 5 : chaque délai porte son établissement). Les sauvegardes plus anciennes (formats 2 à 4) s'importent sans perte : leurs délais s'appliquent à chaque établissement du fichier. Conflits de délais affichés par établissement. L'import est refusé s'il porterait le poste au-delà de 1000 établissements.

## Import de travailleurs depuis Excel (lot V)

- Liste des travailleurs : **« Télécharger le modèle »** enregistre un classeur `.xlsx` vide (feuille « Travailleurs », ligne 1 = groupes IDENTITE / FORMATION RP PATIENT / FORMATION RP TRAVAILLEURS / SUIVI MEDICAL / DOSIMETRIE, ligne 2 = les 26 en-têtes) ; **« Importer depuis Excel »** lit un classeur rempli sur ce modèle, au format `.xlsx` ou à l'ancien format `.xls` (décisions utilisateur du 08/12/2026). Le modèle téléchargé reste un `.xlsx`.
- **Modèle fixe** : seule la première feuille est lue ; en-têtes comparés sans tenir compte de la casse, des accents, des retours à la ligne, des espaces répétés ni des points finaux. Toute autre disposition est refusée en citant la première colonne inattendue (son en-tête, jamais une valeur). Lignes vides ignorées, comme celles où seule « ECHEANCE (en année) » du suivi médical est remplie (recopiée sous la liste). Fichiers protégés par mot de passe refusés. Un `.xls` est lu avec les mêmes contrôles ; ses formules ne sont jamais lues, seule la valeur calculée enregistrée par Excel compte.
- **Repris** : nom, prénom, fonction, date de naissance, n° de sécurité sociale, catégorie, n° carte suivi médical, numéro Landauer (porteur dosimétrie passive) ; dans l'habilitation, les dates de formation RP patients, formation RP travailleurs et suivi médical (la plus récente de « MISE A JOUR FAITE LE » et de la date « antérieure ») ; la durée de la visite médicale vient de « ECHEANCE (en année) » du suivi médical, convertie en mois (2 → 24), de 1 à 120 mois ; cellule vide : 12 mois (valeur par défaut de l'écran) ; autre valeur (décimale, texte, hors bornes) : 12 mois et un avertissement sur la ligne. **Ignorés** : échéances des formations, « à faire avant le », VALIDE (l'application recalcule ses échéances), secteur d'activité, Habilitation, APVL.
- **Contrôles** : mêmes règles que le formulaire (n° de sécu avec sa clé, dates JJ/MM/AAAA ou dates Excel, calendrier 1904 des anciens classeurs Mac compris, plausibles et pas dans le futur, naissance entre 14 et 100 ans) ; une date de formation ou de suivi médical antérieure à la date de naissance de la ligne est une erreur. Une ligne invalide n'est pas importée ; l'aperçu donne la ligne, la colonne et la raison, jamais la valeur. Fonction ou catégorie non reconnue : champ laissé vide avec un avertissement (à compléter sur la fiche).
- **Doublons** : un travailleur de l'établissement actif avec le même n° de sécu, ou les mêmes nom + prénom + date de naissance (casse, accents et espaces ignorés), est ignoré et signalé ; sans date de naissance des deux côtés, le nom seul ne suffit pas, et deux n° de sécu différents désignent deux personnes ; une fiche existante n'est jamais modifiée. Les doublons à l'intérieur du fichier sont aussi signalés. Les autres établissements ne sont jamais lus.
- **Déroulé** : analyse (rien n'est écrit) → aperçu (à importer / déjà présents / erreurs) → « Importer N travailleurs » → tout est refait et écrit en une seule transaction dans l'établissement actif, puis compte rendu. Analyse périmée (30 min, reconnexion), établissement actif changé ou base modifiée entre-temps : import refusé, rien n'est écrit. Limites : 10 Mo, 5000 lignes ; le fichier n'est que lu, aucune copie n'est gardée hors de la base chiffrée.

## Liens

- [database.md](./database.md) — schéma complet, triggers et vues
- [backend.md](./backend.md) — commandes Tauri, logique de calcul
- [security.md](./security.md) — gestion des données sensibles et chiffrement
