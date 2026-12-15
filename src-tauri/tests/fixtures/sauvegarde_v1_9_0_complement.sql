-- ============================================================
-- Complément de démonstration de la fixture `sauvegarde_v1_9_0_demo.pcrexp` (lot W6).
-- Exécuté après le seed_demo.sql de la v1.9.0 par le générateur (voir README.md) ; données
-- entièrement fictives. Couvre ce que le seed n'a pas : un second établissement (dates
-- d'enregistrement et IRSN), une visite à durée choisie, une visite à date de péremption,
-- une évaluation des compétences terminée, un CQ externe planifié et des documents joints.
-- ============================================================

INSERT INTO etablissement
    (id, denomination, statut_juridique, adresse, code_postal, ville,
     numero_enregistrement, enregistrement_date_echeance, irsn_date_envoi, irsn_date_echeance)
VALUES
    (2, 'Centre Imagerie Démo', 'SAS', '3 avenue des Essais', '69003', 'Lyon',
     'ENR-DEMO-0002', '2028-06-30', '2026-02-01', '2027-02-01');

INSERT INTO travailleur
    (id, etablissement_id, nom, prenom, sexe, date_naissance, fonction,
     date_debut_activite, categorie_reglementaire, numero_adeli_rpps)
VALUES
    (5, 2, 'Petit', 'Julie', 'F', '1992-02-29', 'MERM', '2018-09-03', 'B', '50001112233'),
    (6, 2, 'Moreau', 'Hugo', 'M', '1980-12-31', 'Cardiologue', '2010-01-04', 'A', '60004445566');

INSERT INTO habilitation
    (travailleur_id, dosimetrie_passive_date, dosimetrie_operationnelle_date,
     formation_rp_travailleurs_date, formation_rp_patients_date,
     visite_medicale_date, visite_medicale_duree_mois, visite_medicale_date_peremption)
VALUES
    (5, '2026-01-05', '2026-01-05', '2025-03-12', '2024-10-01', '2025-09-30', 24, NULL),
    (6, '2025-06-01', NULL,         '2021-05-17', NULL,         '2024-01-15', NULL, '2027-01-15');

INSERT INTO appareil
    (id, etablissement_id, designation, marque, modele, numero_serie, type,
     annee_mise_en_service, date_mise_en_service, lieu_utilisation, utilisation_partagee,
     tension_nominale_kv, intensite_maximale_ma)
VALUES
    (3, 2, 'Arceau de démonstration', 'Philips', 'Zenition 70', 'SN-ZEN-2023-042',
     'Deplacable', 2023, '2023-03-20', 'Salle hybride', 0, 120.0, 250.0);

INSERT INTO verification_technique (id, appareil_id, type, date_realisation, realise_par, organisme)
VALUES (5, 3, 'annuelle_interne', '2026-04-14', 'J. Petit (PCR)', NULL);

-- CQ externe planifié (non réalisé) : le trigger crée ses 3 internes (+3, +6, +9 mois, bornés
-- au dernier jour du mois).
INSERT INTO controle_qualite (id, appareil_id, type, date_realisation, date_echeance, organisme, statut)
VALUES (20, 3, 'externe', NULL, '2027-01-31', 'Organisme Démo', 'planifie');

INSERT INTO travailleur_appareil (travailleur_id, appareil_id) VALUES (5, 3);
INSERT INTO formation_appareil (travailleur_id, appareil_id, date_formation) VALUES (5, 3, '2025-11-04');

-- Évaluation terminée, tous les items de la grille cotés « A » (travailleur 5).
INSERT INTO evaluation (id, travailleur_id, date_evaluation, grille, brouillon)
VALUES (1, 5, '2025-12-01', 'manipulateur_ci_v1', 0);
INSERT INTO evaluation_item (evaluation_id, code, section, libelle, ordre, cotation)
VALUES
    (1, 'dosimetre_passif', 'Suivis dosimétriques', 'Porter son dosimètre passif', 1, 'A'),
    (1, 'dosimetre_operationnel', 'Suivis dosimétriques', 'Porter son dosimètre opérationnel', 2, 'A'),
    (1, 'epi', 'Suivis dosimétriques', 'Porter les EPI', 3, 'A'),
    (1, 'mise_sous_tension', 'En salle d''intervention', 'Mise sous tension et hors tension de l''appareil', 4, 'A'),
    (1, 'mise_en_marche', 'En salle d''intervention', 'Mise en marche de l''appareil', 5, 'A'),
    (1, 'enregistrement_patient', 'En salle d''intervention', 'Enregistrer le patient à la console après vérification de son identité', 6, 'A'),
    (1, 'patients_a_risques', 'En salle d''intervention', 'Détecter les patients à risques (femme enceinte, examens RX itératifs, patient en surpoids, radiosensibilité spécifique)', 7, 'A'),
    (1, 'protocole_acquisition', 'En salle d''intervention', 'Vérifier que le protocole d''acquisition de l''appareil est adapté pendant toute la durée de l''examen', 8, 'A'),
    (1, 'dose_patient', 'En salle d''intervention', 'Tracer la dose patient dans HM Bloc per-opératoire et Atout cœur', 9, 'A'),
    (1, 'depassements_dose_patients', 'En salle d''intervention', 'Détecter les dépassements de dose patients et les tracer dans le tableau de suivi', 10, 'A'),
    (1, 'arrets_urgence', 'En salle d''intervention', 'Connaître les emplacements des arrêts d''urgence', 11, 'A'),
    (1, 'evenement_significatif', 'Démarche qualité', 'Savoir identifier un évènement significatif en radioprotection et le signaler en utilisant le protocole ESR', 12, 'A'),
    (1, 'protocoles_actes', 'Démarche qualité', 'Savoir chercher les protocoles d''actes courants en cardiologie interventionnelle', 13, 'A'),
    (1, 'tracer_depassements', 'Démarche qualité', 'Savoir tracer les dépassements de dose dans le tableau de suivi', 14, 'A');

-- Documents joints (fichiers écrits par le générateur dans `documents/`, contenus fictifs).
INSERT INTO document (id, entity_type, entity_id, type_document, nom_fichier, chemin_relatif, uploaded_at)
VALUES
    (1, 'appareil', 1, 'notice', 'notice-artis.pdf', 'documents/demo-notice.pdf', '2026-03-02 09:15:00'),
    (2, 'verification', 2, 'rapport', 'rapport-apave-2024.pdf', 'documents/demo-rapport.pdf', '2026-03-02 09:16:00'),
    (3, 'panne', 1, 'bon_intervention', 'bon-intervention.pdf', 'documents/demo-bon.pdf', '2026-03-02 09:17:00'),
    (4, 'travailleur', 5, 'attestation', 'attestation.png', 'documents/demo-attestation.png', '2026-03-02 09:18:00'),
    (5, 'etablissement', 2, 'kbis', 'kbis-demo.pdf', 'documents/demo-kbis.pdf', '2026-03-02 09:19:00');
