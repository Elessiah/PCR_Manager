-- ============================================================
-- Seed de démonstration — ne pas exécuter en production
-- Objectif : couvrir les différents états UI (OK / proche échéance / expiré)
-- ============================================================

INSERT OR IGNORE INTO etablissement
    (id, denomination, statut_juridique, siret, adresse, code_postal, ville,
     telephone, email, site_internet)
VALUES
    (1, 'Cabinet Cardio Démo', 'SARL', '12345678900015',
     '12 rue de la Cardiologie', '75008', 'Paris',
     '01 23 45 67 89', 'contact@cardio-demo.fr', 'https://cardio-demo.fr');

INSERT OR IGNORE INTO travailleur
    (id, etablissement_id, nom, prenom, sexe, date_naissance,
     fonction, date_debut_activite, categorie_reglementaire,
     numero_adeli_rpps, email, telephone)
VALUES
    (1, 1, 'Martin',  'Sophie',  'F', '1978-03-15',
     'Cardiologue_liberal', '2008-09-01', 'B',
     '10001234567', 's.martin@cardio-demo.fr',  '06 12 34 56 78'),
    (2, 1, 'Dubois',  'Lucas',   'M', '1985-07-22',
     'MERM',               '2012-01-10', 'A',
     '20009876543', 'l.dubois@cardio-demo.fr',  '06 98 76 54 32'),
    (3, 1, 'Leroy',   'Camille', 'F', '1990-11-04',
     'Infirmier',          '2015-06-15', 'B',
     '30005551122', 'c.leroy@cardio-demo.fr',   '06 55 11 22 33'),
    (4, 1, 'Bernard', 'Thomas',  'M', '1988-04-09',
     'Cardiologue',        '2026-03-01', 'A',
     '40008887766', 't.bernard@cardio-demo.fr', '06 88 77 66 55');

INSERT OR IGNORE INTO habilitation
    (id, travailleur_id,
     dosimetrie_passive_date, dosimetrie_operationnelle_date,
     formation_rp_travailleurs_date, formation_rp_patients_date,
     visite_medicale_date)
VALUES
    (1, 1, '2026-01-15', '2026-01-15', '2024-02-10', '2022-05-20', '2026-03-10'),
    (2, 2, '2026-02-01', '2026-02-01', '2023-06-15', '2024-03-15', '2025-06-20'),
    (3, 3, '2025-12-10', NULL,         '2022-11-08', NULL,          '2024-09-25'),
    (4, 4, '2026-03-15', '2026-03-15', '2025-01-20', NULL,          '2026-03-01');

INSERT OR IGNORE INTO appareil
    (id, etablissement_id, designation, marque, modele, numero_serie, type,
     annee_mise_en_service, date_mise_en_service, lieu_utilisation, utilisation_partagee,
     tension_nominale_kv, intensite_maximale_ma)
VALUES
    (1, 1, 'Salle de coronarographie 1', 'Siemens', 'Artis Q', 'SN-AQ-2019-001',
     'Fixe', 2019, '2019-04-01', 'Bloc Cardio - Salle 1', 0, 125.0, 1000.0),
    (2, 1, 'C-arm mobile bloc', 'GE Healthcare', 'OEC Elite', 'SN-OEC-2021-007',
     'Deplacable', 2021, '2021-02-15', 'Bloc opératoire', 1, 110.0, 600.0);

INSERT OR IGNORE INTO verification_technique
    (id, appareil_id, type, date_realisation, realise_par, organisme, observations)
VALUES
    (1, 1, 'annuelle_interne',  '2025-11-20', 'L. Dubois (PCR)', NULL,
     'RAS, conformité OK'),
    (2, 1, 'triennale_externe', '2024-05-15', NULL, 'APAVE',
     'Rapport n°APV-2024-1289 — conforme, prochain contrôle 2027-05'),
    (3, 2, 'annuelle_interne',  '2025-06-10', 'L. Dubois (PCR)', NULL,
     'RAS — prochain contrôle 2026-06'),
    (4, 2, 'triennale_externe', '2024-11-08', NULL, 'Bureau Veritas',
     'Conforme, prochain contrôle 2027-11');

INSERT OR IGNORE INTO controle_qualite
    (id, appareil_id, type, date_realisation, date_echeance, organisme, statut)
VALUES
    (1, 1, 'externe', '2025-11-20', '2025-11-20', 'APAVE',          'realise'),
    (5, 2, 'externe', '2026-01-10', '2026-01-10', 'Bureau Veritas', 'realise');

-- Formation aux appareils (lot G) : travailleur 4 affecté à l'appareil 1 sans formation
-- (« À former »). Aucune évaluation des compétences n'est semée : les travailleurs affectés
-- restent « Non évalué » (habilitation « Partielle ») même formés.
INSERT OR IGNORE INTO travailleur_appareil (travailleur_id, appareil_id)
VALUES (1, 1), (2, 1), (4, 1), (2, 2);

INSERT OR IGNORE INTO formation_appareil (travailleur_id, appareil_id, date_formation)
VALUES
    (1, 1, '2025-09-15'),
    (2, 1, '2025-10-01'),
    (2, 2, '2025-10-15');

-- Lot H : la vérification technique interne 1 est saisie avec la grille, un item « À réaliser »
-- (affichage) ; une panne et une maintenance préventive sans PDF (« Rapport manquant »).
INSERT OR IGNORE INTO vt_interne_grille
    (verification_id, intervenant, salle, detecteur_marque, detecteur_type, detecteur_numero,
     detecteur_date_etalonnage, reglage_distance, reglage_kv, reglage_ma, reglage_mode,
     dose_1m, dose_paravent, dose_poste_commande, dose_salle_reveil)
VALUES
    (1, 'L. Dubois (PCR)', 'Bloc Cardio - Salle 1', 'Détecteur Démo', 'Chambre d''ionisation',
     'DET-DEMO-01', '2025-05-02', '1 m', 80.0, 2.0, 'Scopie', 12.5, 0.4, 0.1, 0.0);

INSERT OR IGNORE INTO vt_interne_item (verification_id, code, cotation)
VALUES
    (1, 'voyants_lumineux', 'C'),
    (1, 'etat_installation', 'C'),
    (1, 'affichages', 'AR'),
    (1, 'declencheurs', 'C'),
    (1, 'generateurs', 'C'),
    (1, 'arret_urgence', 'C'),
    (1, 'marquage_ce', 'C'),
    (1, 'porte_adjacente', 'C');

INSERT OR IGNORE INTO panne (id, appareil_id, type_panne, date_panne, constat)
VALUES (1, 2, 'Défaut du générateur', '2025-10-03', 'Message d''erreur au démarrage, appareil redémarré par le fournisseur.');

INSERT OR IGNORE INTO maintenance_preventive (id, appareil_id, date_maintenance, constat, intervenant)
VALUES (1, 1, '2025-09-02', 'Maintenance annuelle sans remarque.', 'Fournisseur Démo');
