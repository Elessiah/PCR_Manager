-- ============================================================
-- Schéma SQLite — Application Suivi Radioprotection
-- Chiffrement : SQLCipher (AES-256)
-- Dates       : ISO 8601 (TEXT) — ex: '2026-05-15'
-- Booléens    : INTEGER 0/1
-- ============================================================

PRAGMA foreign_keys = ON;
PRAGMA journal_mode = WAL;

-- ------------------------------------------------------------
-- ÉTABLISSEMENTS
-- ------------------------------------------------------------
CREATE TABLE IF NOT EXISTS etablissement (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    denomination        TEXT    NOT NULL,
    statut_juridique    TEXT,
    siret               TEXT    CHECK(siret IS NULL OR length(siret) = 14),
    adresse             TEXT,
    code_postal         TEXT,
    ville               TEXT,
    telephone           TEXT,
    email               TEXT,
    site_internet       TEXT,
    kbis_chemin         TEXT,
    created_at          TEXT    NOT NULL DEFAULT (datetime('now')),
    updated_at          TEXT    NOT NULL DEFAULT (datetime('now')),
    -- Migration 5 (lot D) : numéro d'enregistrement et inventaire IRSN (dates ISO AAAA-MM-JJ).
    numero_enregistrement        TEXT,
    enregistrement_date_echeance TEXT,
    irsn_date_envoi              TEXT,
    irsn_date_echeance           TEXT,
    -- Migration 8 (lot F) : logo de l'en-tête des PDF (PNG ou JPEG), dans la base chiffrée.
    logo                         BLOB,
    logo_mime                    TEXT CHECK(logo_mime IS NULL OR logo_mime IN ('image/png', 'image/jpeg'))
);

-- ------------------------------------------------------------
-- TRAVAILLEURS
-- ------------------------------------------------------------
CREATE TABLE IF NOT EXISTS travailleur (
    id                                INTEGER PRIMARY KEY AUTOINCREMENT,
    etablissement_id                  INTEGER NOT NULL
                                          REFERENCES etablissement(id)
                                          ON DELETE CASCADE,
    nom                               TEXT    NOT NULL,
    prenom                            TEXT    NOT NULL,
    sexe                              TEXT    CHECK(sexe IN ('M', 'F', 'Autre')),
    date_naissance                    TEXT,
    lieu_naissance                    TEXT,
    pays_naissance                    TEXT,
    fonction                          TEXT    CHECK(fonction IN (
                                          'Cardiologue',
                                          'Cardiologue_liberal',
                                          'MERM',
                                          'Infirmier'
                                      )),
    date_debut_activite               TEXT,
    categorie_reglementaire           TEXT    CHECK(categorie_reglementaire IN ('A', 'B')),
    numero_adeli_rpps                 TEXT,
    email                             TEXT,
    telephone                         TEXT,
    numero_securite_sociale           TEXT,
    numero_porteur_dosimetrie_passive TEXT,
    numero_suivi_medical              TEXT,
    numero_dosimetrie_operationnelle  TEXT,
    created_at                        TEXT    NOT NULL DEFAULT (datetime('now')),
    updated_at                        TEXT    NOT NULL DEFAULT (datetime('now'))
);

-- ------------------------------------------------------------
-- HABILITATION
-- ------------------------------------------------------------
CREATE TABLE IF NOT EXISTS habilitation (
    id                                  INTEGER PRIMARY KEY AUTOINCREMENT,
    travailleur_id                      INTEGER NOT NULL UNIQUE
                                            REFERENCES travailleur(id)
                                            ON DELETE CASCADE,
    dosimetrie_passive_date             TEXT,
    dosimetrie_operationnelle_date      TEXT,
    formation_rp_travailleurs_date      TEXT,
    formation_rp_patients_date          TEXT,
    visite_medicale_date                TEXT,
    updated_at                          TEXT    NOT NULL DEFAULT (datetime('now')),
    visite_medicale_date_peremption     TEXT,
    visite_medicale_duree_mois          INTEGER,
    delai_alerte_dosimetrie_passive     INTEGER,
    delai_alerte_dosimetrie_op          INTEGER,
    delai_alerte_formation_rp_trav      INTEGER,
    delai_alerte_formation_rp_pat       INTEGER,
    delai_alerte_visite_med             INTEGER
);

-- ------------------------------------------------------------
-- CONFIGURATION DÉLAIS D'ALERTE HABILITATION (défauts globaux)
-- ------------------------------------------------------------
CREATE TABLE IF NOT EXISTS habilitation_config (
    item_type         TEXT    PRIMARY KEY,
    delai_alerte_mois INTEGER NOT NULL
);

INSERT OR IGNORE INTO habilitation_config (item_type, delai_alerte_mois) VALUES
    ('dosimetrie_passive',        1),
    ('dosimetrie_operationnelle', 1),
    ('formation_rp_travailleur',  1),
    ('formation_rp_patient',      1),
    ('visite_medicale',           3),
    -- Délais de rappel des appareils (lot H, réglables pour l'établissement).
    ('controle_qualite',          2),
    ('vt_interne',                1),
    ('vt_externe',                3);

-- ------------------------------------------------------------
-- DÉLAIS D'ALERTE PAR ÉTABLISSEMENT (lot T, migration 11)
-- Chaque établissement a ses propres délais par défaut. `habilitation_config` ne sert plus que
-- de modèle : valeurs reprises par un nouvel établissement, et valeur lue pour un item qui
-- manquerait ici. Supprimés avec l'établissement.
-- ------------------------------------------------------------
CREATE TABLE IF NOT EXISTS etablissement_delai_alerte (
    etablissement_id  INTEGER NOT NULL REFERENCES etablissement(id) ON DELETE CASCADE,
    item_type         TEXT    NOT NULL,
    delai_alerte_mois INTEGER NOT NULL,
    PRIMARY KEY (etablissement_id, item_type)
);

-- ------------------------------------------------------------
-- APPAREILS
-- ------------------------------------------------------------
CREATE TABLE IF NOT EXISTS appareil (
    id                      INTEGER PRIMARY KEY AUTOINCREMENT,
    etablissement_id        INTEGER NOT NULL
                                REFERENCES etablissement(id)
                                ON DELETE CASCADE,
    designation             TEXT    NOT NULL,
    marque                  TEXT,
    modele                  TEXT,
    numero_serie            TEXT,
    type                    TEXT    CHECK(type IN ('Fixe', 'Deplacable')),
    annee_mise_en_service   INTEGER,
    lieu_utilisation        TEXT,
    utilisation_partagee    INTEGER NOT NULL DEFAULT 0
                                CHECK(utilisation_partagee IN (0, 1)),
    tension_nominale_kv     REAL,
    intensite_maximale_ma   REAL,
    created_at              TEXT    NOT NULL DEFAULT (datetime('now')),
    updated_at              TEXT    NOT NULL DEFAULT (datetime('now')),
    -- Lot H (migration 10) : date de mise en service (AAAA-MM-JJ) ; `annee_mise_en_service`
    -- en est dérivée (année) à l'enregistrement.
    date_mise_en_service    TEXT
);

-- ------------------------------------------------------------
-- ÉVALUATION DES COMPÉTENCES PAR GRILLE (lot F, remplace les compétences générales)
-- Historique conservé, une évaluation par travailleur et par date (modifiable, supprimable) ;
-- brouillon : grille incomplète, ne compte nulle part. Chaque item coté garde son code stable
-- et une copie de son libellé et de sa section.
-- ------------------------------------------------------------
CREATE TABLE IF NOT EXISTS evaluation (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    travailleur_id  INTEGER NOT NULL REFERENCES travailleur(id) ON DELETE CASCADE,
    date_evaluation TEXT    NOT NULL,
    grille          TEXT    NOT NULL,
    brouillon       INTEGER NOT NULL DEFAULT 0 CHECK(brouillon IN (0, 1)),
    created_at      TEXT    NOT NULL DEFAULT (datetime('now')),
    UNIQUE(travailleur_id, date_evaluation)
);
CREATE TABLE IF NOT EXISTS evaluation_item (
    id            INTEGER PRIMARY KEY AUTOINCREMENT,
    evaluation_id INTEGER NOT NULL REFERENCES evaluation(id) ON DELETE CASCADE,
    code          TEXT    NOT NULL,
    section       TEXT    NOT NULL,
    libelle       TEXT    NOT NULL,
    ordre         INTEGER NOT NULL,
    cotation      TEXT    NOT NULL CHECK(cotation IN ('A', 'E', 'N', 'NV')),
    UNIQUE(evaluation_id, code)
);
CREATE INDEX IF NOT EXISTS idx_evaluation_item_evaluation ON evaluation_item(evaluation_id);

-- ------------------------------------------------------------
-- ASSIGNATION TRAVAILLEUR ↔ APPAREIL
-- ------------------------------------------------------------
CREATE TABLE IF NOT EXISTS travailleur_appareil (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    travailleur_id INTEGER NOT NULL REFERENCES travailleur(id) ON DELETE CASCADE,
    appareil_id    INTEGER NOT NULL REFERENCES appareil(id)    ON DELETE CASCADE,
    UNIQUE(travailleur_id, appareil_id)
);

CREATE INDEX IF NOT EXISTS idx_ta_travailleur ON travailleur_appareil(travailleur_id);

-- ------------------------------------------------------------
-- FORMATION AUX APPAREILS (lot G, remplace les compétences par appareil)
-- Une date de formation permanente par couple travailleur ↔ appareil (aucune péremption).
-- Gardée quand l'appareil est retiré au travailleur ; supprimée avec l'un ou l'autre.
-- ------------------------------------------------------------
CREATE TABLE IF NOT EXISTS formation_appareil (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    travailleur_id  INTEGER NOT NULL REFERENCES travailleur(id) ON DELETE CASCADE,
    appareil_id     INTEGER NOT NULL REFERENCES appareil(id)    ON DELETE CASCADE,
    date_formation  TEXT    NOT NULL,
    created_at      TEXT    NOT NULL DEFAULT (datetime('now')),
    UNIQUE(travailleur_id, appareil_id)
);

CREATE INDEX IF NOT EXISTS idx_fa_appareil ON formation_appareil(appareil_id);

-- ------------------------------------------------------------
-- VÉRIFICATIONS TECHNIQUES
-- ------------------------------------------------------------
CREATE TABLE IF NOT EXISTS verification_technique (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    appareil_id      INTEGER NOT NULL REFERENCES appareil(id) ON DELETE CASCADE,
    type             TEXT    NOT NULL
                         CHECK(type IN ('annuelle_interne', 'triennale_externe')),
    date_realisation TEXT    NOT NULL,
    realise_par      TEXT,
    organisme        TEXT,
    observations     TEXT,
    created_at       TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE VIEW IF NOT EXISTS v_prochaine_verification AS
SELECT
    vt.appareil_id,
    vt.type,
    MAX(vt.date_realisation) AS derniere_date,
    CASE vt.type
        WHEN 'annuelle_interne'  THEN date(MAX(vt.date_realisation), '+1 year')
        WHEN 'triennale_externe' THEN date(MAX(vt.date_realisation), '+3 years')
    END AS prochaine_echeance
FROM verification_technique vt
GROUP BY vt.appareil_id, vt.type;

-- ------------------------------------------------------------
-- MAINTENANCES (lot H) : pannes et maintenances préventives, sans échéance ni effet sur le
-- statut de l'appareil. Rapport / bon d'intervention : table `document`.
-- ------------------------------------------------------------
CREATE TABLE IF NOT EXISTS panne (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    appareil_id INTEGER NOT NULL REFERENCES appareil(id) ON DELETE CASCADE,
    type_panne  TEXT    NOT NULL,
    date_panne  TEXT    NOT NULL,
    constat     TEXT    NOT NULL,
    created_at  TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_panne_appareil ON panne(appareil_id);

CREATE TABLE IF NOT EXISTS maintenance_preventive (
    id               INTEGER PRIMARY KEY AUTOINCREMENT,
    appareil_id      INTEGER NOT NULL REFERENCES appareil(id) ON DELETE CASCADE,
    date_maintenance TEXT    NOT NULL,
    constat          TEXT,
    intervenant      TEXT,
    created_at       TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_preventive_appareil ON maintenance_preventive(appareil_id);

-- ------------------------------------------------------------
-- GRILLE DE VÉRIFICATION TECHNIQUE INTERNE (lot H) : une grille par vérification
-- `annuelle_interne` saisie dans l'application (une vérification sans grille est une saisie
-- simple, date + rapport PDF). Tout est obligatoire ; doses en µSv/h, sans seuil.
-- ------------------------------------------------------------
CREATE TABLE IF NOT EXISTS vt_interne_grille (
    verification_id           INTEGER PRIMARY KEY
                                  REFERENCES verification_technique(id) ON DELETE CASCADE,
    intervenant               TEXT    NOT NULL,
    salle                     TEXT    NOT NULL,
    detecteur_marque          TEXT    NOT NULL,
    detecteur_type            TEXT    NOT NULL,
    detecteur_numero          TEXT    NOT NULL,
    detecteur_date_etalonnage TEXT    NOT NULL,
    reglage_distance          TEXT    NOT NULL,
    reglage_kv                REAL    NOT NULL,
    reglage_ma                REAL    NOT NULL,
    reglage_mode              TEXT    NOT NULL,
    dose_1m                   REAL    NOT NULL,
    dose_paravent             REAL    NOT NULL,
    dose_poste_commande       REAL    NOT NULL,
    dose_salle_reveil         REAL    NOT NULL
);

-- Cotation de chaque élément : C (conforme), NC (non concerné), AR (à réaliser). Un élément AR
-- reste ouvert (action « À réaliser ») jusqu'à « Marquer comme fait » (ar_fait_le) ou jusqu'à
-- la vérification interne suivante.
CREATE TABLE IF NOT EXISTS vt_interne_item (
    id              INTEGER PRIMARY KEY AUTOINCREMENT,
    verification_id INTEGER NOT NULL REFERENCES verification_technique(id) ON DELETE CASCADE,
    code            TEXT    NOT NULL,
    cotation        TEXT    NOT NULL CHECK(cotation IN ('C', 'NC', 'AR')),
    ar_fait_le      TEXT,
    ar_commentaire  TEXT,
    UNIQUE(verification_id, code)
);

-- ------------------------------------------------------------
-- CONTRÔLES QUALITÉ
-- ------------------------------------------------------------
CREATE TABLE IF NOT EXISTS controle_qualite (
    id                  INTEGER PRIMARY KEY AUTOINCREMENT,
    appareil_id         INTEGER NOT NULL REFERENCES appareil(id) ON DELETE CASCADE,
    type                TEXT    NOT NULL
                            CHECK(type IN ('externe', 'partiel_interne', 'complet_interne')),
    date_realisation    TEXT,
    date_echeance       TEXT    NOT NULL,
    controle_externe_id INTEGER REFERENCES controle_qualite(id),
    organisme           TEXT,
    realise_par         TEXT,
    statut              TEXT    NOT NULL DEFAULT 'planifie'
                            CHECK(statut IN ('planifie', 'realise', 'en_retard')),
    observations        TEXT,
    created_at          TEXT    NOT NULL DEFAULT (datetime('now'))
);

CREATE INDEX IF NOT EXISTS idx_cq_appareil ON controle_qualite(appareil_id);

-- ------------------------------------------------------------
-- DOCUMENTS
-- ------------------------------------------------------------
CREATE TABLE IF NOT EXISTS document (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,
    entity_type    TEXT    NOT NULL
                       CHECK(entity_type IN ('etablissement', 'travailleur', 'appareil',
                                             'controle_qualite', 'verification', 'panne', 'preventive')),
    entity_id      INTEGER NOT NULL,
    type_document  TEXT    NOT NULL,
    nom_fichier    TEXT    NOT NULL,
    chemin_relatif TEXT    NOT NULL,
    uploaded_at    TEXT    NOT NULL DEFAULT (datetime('now'))
);

-- ------------------------------------------------------------
-- JOURNAL D'ACCÈS (RGPD Art. 32)
-- ------------------------------------------------------------
CREATE TABLE IF NOT EXISTS journal_acces (
    id         INTEGER PRIMARY KEY AUTOINCREMENT,
    horodatage TEXT    NOT NULL DEFAULT (datetime('now')),
    operation  TEXT    NOT NULL CHECK(operation IN ('LECTURE', 'CREATION', 'MODIFICATION', 'SUPPRESSION')),
    entite     TEXT    NOT NULL,
    entite_id  INTEGER,
    champ_nir  INTEGER NOT NULL DEFAULT 0 CHECK(champ_nir IN (0, 1))
);

CREATE INDEX IF NOT EXISTS idx_ja_horodatage ON journal_acces(horodatage);

-- Rappel de sauvegarde (lot W2, migration 12) : une ligne. `modifications` compte les lignes
-- créées / modifiées / supprimées dans les tables de données (déclencheurs ci-dessous, quelle
-- que soit la commande qui écrit) ; `modifications_sauvegardees` est sa valeur au moment où la
-- dernière sauvegarde enregistrée a été préparée (écart = écritures non sauvegardées). Une
-- opération sur plusieurs lignes compte chaque ligne (rappel plus tôt, jamais oublié).
-- Déclencheurs `trg_suivi_<table>_i/_u/_d` créés par `db::creer_declencheurs_suivi` à chaque
-- ouverture (colonnes lues par PRAGMA table_info) : une mise à jour ne compte que si une
-- colonne autre que `updated_at` change (jamais en double avec les déclencheurs updated_at).
-- Les tables techniques (journal d'accès, registre CNIL, génération CQ suspendue) ne comptent pas.
CREATE TABLE IF NOT EXISTS sauvegarde_suivi (
    id                   INTEGER PRIMARY KEY CHECK(id = 1),
    derniere_sauvegarde  TEXT,
    modifications        INTEGER NOT NULL DEFAULT 0,
    modifications_sauvegardees INTEGER NOT NULL DEFAULT 0
);
INSERT OR IGNORE INTO sauvegarde_suivi (id, derniere_sauvegarde, modifications, modifications_sauvegardees) VALUES (1, NULL, 0, 0);
-- Ancien comptage par le journal d'accès (premières versions de la branche W2) : retiré, il
-- ne voyait pas les écritures non journalisées (affectations, délais) et compterait en double.
DROP TRIGGER IF EXISTS trg_sauvegarde_suivi_modification;

-- ------------------------------------------------------------
-- REGISTRE DES TRAITEMENTS (CNIL)
-- ------------------------------------------------------------
CREATE TABLE IF NOT EXISTS registre_traitement (
    id                 INTEGER PRIMARY KEY AUTOINCREMENT,
    code               TEXT NOT NULL UNIQUE,
    finalite           TEXT NOT NULL,
    base_legale        TEXT NOT NULL,
    categories_donnees TEXT NOT NULL,
    duree_conservation TEXT NOT NULL,
    destinataires      TEXT,
    mesures_securite   TEXT,
    created_at         TEXT NOT NULL DEFAULT (datetime('now'))
);

INSERT OR IGNORE INTO registre_traitement
    (code, finalite, base_legale, categories_donnees, duree_conservation, destinataires, mesures_securite)
VALUES
    ('DOSIMETRIE_NIR',
     'Suivi dosimetrique des travailleurs exposes aux rayonnements ionisants',
     'Code du travail Art. L4451-1 et R4453-1 -- obligation legale employeur',
     'NIR, nom, prenom, date naissance, categorie reglementaire, donnees dosimeriques',
     'Duree emploi + 10 ans (Code du travail R4453-23)',
     'PCR (Personne Competente en Radioprotection) uniquement',
     'Chiffrement AES-256 SQLCipher, acces authentifie, journal_acces (RGPD Art. 32)');

-- ------------------------------------------------------------
-- TRIGGERS — updated_at automatique
-- ------------------------------------------------------------
CREATE TRIGGER IF NOT EXISTS trg_etablissement_updated
    AFTER UPDATE ON etablissement
    BEGIN
        UPDATE etablissement SET updated_at = datetime('now') WHERE id = NEW.id;
    END;

CREATE TRIGGER IF NOT EXISTS trg_travailleur_updated
    AFTER UPDATE ON travailleur
    BEGIN
        UPDATE travailleur SET updated_at = datetime('now') WHERE id = NEW.id;
    END;

CREATE TRIGGER IF NOT EXISTS trg_appareil_updated
    AFTER UPDATE ON appareil
    BEGIN
        UPDATE appareil SET updated_at = datetime('now') WHERE id = NEW.id;
    END;

CREATE TRIGGER IF NOT EXISTS trg_habilitation_updated
    AFTER UPDATE ON habilitation
    BEGIN
        UPDATE habilitation SET updated_at = datetime('now') WHERE id = NEW.id;
    END;

-- ------------------------------------------------------------
-- TRIGGER — génération automatique des CQ internes
-- ------------------------------------------------------------
-- Drapeau de suspension : tant qu'une ligne existe, le trigger ne génère rien.
-- Posé par l'import (dans sa transaction) pour ne pas recréer les internes
-- déjà présents dans le fichier importé ; vidé au démarrage par sécurité.
CREATE TABLE IF NOT EXISTS cq_generation_suspendue (
    id INTEGER PRIMARY KEY CHECK(id = 1)
);

-- Échéances à +3/+6/+9 mois bornées au dernier jour du mois (31/05 → 31/08, 30/11, 28/02)
-- comme addMonthsIso côté front ; date() seul déborderait (31/05 + 6 mois → 01/12).
-- NB : `run_migrations` fait un DROP TRIGGER avant d'exécuter ce fichier,
-- donc toute modification ci-dessous s'applique aussi aux bases existantes.
CREATE TRIGGER IF NOT EXISTS trg_generer_cq_internes
    AFTER INSERT ON controle_qualite
    WHEN NEW.type = 'externe'
     AND NOT EXISTS (SELECT 1 FROM cq_generation_suspendue)
    BEGIN
        INSERT INTO controle_qualite
            (appareil_id, type, date_echeance, controle_externe_id, statut)
        VALUES
            (NEW.appareil_id, 'partiel_interne',
             min(date(NEW.date_echeance, '+3 months'),
                 date(NEW.date_echeance, 'start of month', '+4 months', '-1 day')), NEW.id, 'planifie');

        INSERT INTO controle_qualite
            (appareil_id, type, date_echeance, controle_externe_id, statut)
        VALUES
            (NEW.appareil_id, 'complet_interne',
             min(date(NEW.date_echeance, '+6 months'),
                 date(NEW.date_echeance, 'start of month', '+7 months', '-1 day')), NEW.id, 'planifie');

        INSERT INTO controle_qualite
            (appareil_id, type, date_echeance, controle_externe_id, statut)
        VALUES
            (NEW.appareil_id, 'partiel_interne',
             min(date(NEW.date_echeance, '+9 months'),
                 date(NEW.date_echeance, 'start of month', '+10 months', '-1 day')), NEW.id, 'planifie');
    END;

