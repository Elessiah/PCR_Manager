export interface Etablissement {
  id: number;
  denomination: string;
  statut_juridique: string | null;
  siret: string | null;
  adresse: string | null;
  code_postal: string | null;
  ville: string | null;
  telephone: string | null;
  email: string | null;
  site_internet: string | null;
  kbis_chemin: string | null;
  created_at: string;
  updated_at: string;
  /** Numéro d'enregistrement et sa date d'échéance (ISO AAAA-MM-JJ). */
  numero_enregistrement?: string | null;
  enregistrement_date_echeance?: string | null;
  /** Inventaire IRSN : date d'envoi et date d'échéance (ISO AAAA-MM-JJ). */
  irsn_date_envoi?: string | null;
  irsn_date_echeance?: string | null;
}

export interface Travailleur {
  id: number;
  etablissement_id: number;
  nom: string;
  prenom: string;
  sexe: string | null;
  date_naissance: string | null;
  lieu_naissance: string | null;
  pays_naissance: string | null;
  fonction: string | null;
  date_debut_activite: string | null;
  categorie_reglementaire: string | null;
  numero_adeli_rpps: string | null;
  email: string | null;
  telephone: string | null;
  numero_securite_sociale: string | null;
  numero_porteur_dosimetrie_passive: string | null;
  numero_suivi_medical: string | null;
  /** N° attribué au travailleur par l'application de dosimétrie opérationnelle (lot E). */
  numero_dosimetrie_operationnelle: string | null;
  created_at: string;
  updated_at: string;
}

export interface Habilitation {
  id: number;
  travailleur_id: number;
  dosimetrie_passive_date: string | null;
  dosimetrie_operationnelle_date: string | null;
  formation_rp_travailleurs_date: string | null;
  formation_rp_patients_date: string | null;
  visite_medicale_date: string | null;
  visite_medicale_date_peremption: string | null;
  visite_medicale_duree_mois: number | null;
  updated_at: string;
  /** Hérités (sauvegardes antérieures au lot E) : la dosimétrie n'a plus de délai d'alerte. */
  delai_alerte_dosimetrie_passive?: number | null;
  delai_alerte_dosimetrie_op?: number | null;
  delai_alerte_formation_rp_trav: number | null;
  delai_alerte_formation_rp_pat: number | null;
  delai_alerte_visite_med: number | null;
}

export interface HabilitationConfig {
  item_type: string;
  delai_alerte_mois: number;
}

export type HabilitationStatut = 'validee' | 'partielle' | 'non_validee';

export interface HabilitationDetails {
  formation_rp_ok: boolean;
  formation_rp_patients_ok: boolean;
  dosimetries_ok: boolean;
  /** Formation aux appareils ET évaluation des compétences (lots F et G). */
  competences_ok: boolean;
  visite_med_ok: boolean;
  /** Évaluation des compétences : sans appareil, toujours vrai ; avec un appareil, dernière
   *  évaluation existante et entièrement « A ». */
  evaluation_ok?: boolean;
  /** Formation à chaque appareil assigné (lot G) : sans appareil, toujours vrai. */
  formations_ok?: boolean;
}

export interface HabilitationStatus {
  statut: HabilitationStatut;
  details: HabilitationDetails;
}

/** Date de formation d'un travailleur à un appareil (lot G), AAAA-MM-JJ. */
export interface FormationAppareil {
  travailleur_id: number;
  appareil_id: number;
  date_formation: string;
}

/** Travailleur affecté à un appareil, avec sa date de formation (`null` : « À former »). */
export interface AffectationFormation {
  travailleur_id: number;
  date_formation: string | null;
  /** false : appareil retiré au travailleur, date de formation gardée. */
  affecte: boolean;
}

/** Appareil assigné à un travailleur sans date de formation (« À former »). */
export interface AFormer {
  travailleur_id: number;
  appareil_id: number;
}

export interface Appareil {
  id: number;
  etablissement_id: number;
  designation: string;
  marque: string | null;
  modele: string | null;
  numero_serie: string | null;
  type_: string | null;
  /** Déduite de `date_mise_en_service` par le backend (lot H). */
  annee_mise_en_service: number | null;
  /** Date de mise en service (AAAA-MM-JJ), lot H. */
  date_mise_en_service?: string | null;
  lieu_utilisation: string | null;
  utilisation_partagee: number;
  tension_nominale_kv: number | null;
  intensite_maximale_ma: number | null;
  created_at: string;
  updated_at: string;
}

export interface VerificationTechnique {
  id: number;
  appareil_id: number;
  type_: string;
  date_realisation: string;
  realise_par: string | null;
  organisme: string | null;
  observations: string | null;
  created_at: string;
}

export interface ControleQualite {
  id: number;
  appareil_id: number;
  type_: string;
  date_realisation: string | null;
  date_echeance: string;
  controle_externe_id: number | null;
  organisme: string | null;
  realise_par: string | null;
  statut: string;
  observations: string | null;
  created_at: string;
}

export interface Document {
  id: number;
  entity_type: string;
  entity_id: number;
  type_document: string;
  nom_fichier: string;
  chemin_relatif: string;
  uploaded_at: string;
}

/** Panne d'un appareil (lot H) : sans échéance ni effet sur le statut. */
export interface Panne {
  id: number;
  appareil_id: number;
  type_panne: string;
  /** AAAA-MM-JJ. */
  date_panne: string;
  constat: string;
  created_at: string;
}

/** Maintenance préventive d'un appareil (lot H). */
export interface MaintenancePreventive {
  id: number;
  appareil_id: number;
  date_maintenance: string;
  constat: string | null;
  intervenant: string | null;
  created_at: string;
}

/** Cotation d'un item de la grille de VT interne : conforme, non concerné, à réaliser. */
export type CotationVt = 'C' | 'NC' | 'AR';

export interface VtInterneItem {
  id: number;
  code: string;
  cotation: CotationVt;
  /** Item AR marqué fait (AAAA-MM-JJ), sinon null. */
  ar_fait_le: string | null;
  ar_commentaire: string | null;
}

/** Grille d'une vérification technique interne (lot H). */
export interface VtInterneGrille {
  verification_id: number;
  appareil_id: number;
  date_realisation: string;
  intervenant: string;
  salle: string;
  detecteur_marque: string;
  detecteur_type: string;
  detecteur_numero: string;
  detecteur_date_etalonnage: string;
  reglage_distance: string;
  reglage_kv: number;
  reglage_ma: number;
  reglage_mode: string;
  dose_1m: number;
  dose_paravent: number;
  dose_poste_commande: number;
  dose_salle_reveil: number;
  items: VtInterneItem[];
}

/** Historique des contrôles (lot R, commande `historique_controles`) : tout en un appel, lecture
 *  seule. Listes triées par appareil puis du plus récent au plus ancien ; appareils par
 *  désignation. `documents` : seulement les rapports PDF des lignes renvoyées. */
export interface HistoriqueControles {
  appareils: Appareil[];
  controles: ControleQualite[];
  verifications: VerificationTechnique[];
  grilles: VtInterneGrille[];
  pannes: Panne[];
  preventives: MaintenancePreventive[];
  documents: Document[];
}

/** Grille saisie (commande vt_interne_grille_create / update). */
export interface GrilleVtSaisie {
  date_realisation: string;
  intervenant: string;
  salle: string;
  detecteur_marque: string;
  detecteur_type: string;
  detecteur_numero: string;
  detecteur_date_etalonnage: string;
  reglage_distance: string;
  reglage_kv: number;
  reglage_ma: number;
  reglage_mode: string;
  dose_1m: number;
  dose_paravent: number;
  dose_poste_commande: number;
  dose_salle_reveil: number;
  items: { code: string; cotation: CotationVt }[];
}

/** Panne, préventive ou VT interne différente entre ce poste et le fichier (même appareil, même date). */
export interface ConflitMaintenance {
  cle: string;
  appareil: string;
  libelle: string;
  actuel: string;
  importe: string;
}

export interface ChoixMaintenances {
  maintenancesImportees: string[];
  maintenancesVues: { cle: string; actuel: string; importe: string }[];
}

export interface TravailleurAppareil {
  id: number;
  travailleur_id: number;
  appareil_id: number;
}

/** Cotation d'un item de la grille d'évaluation : acquis, en cours, non acquis, non vu. */
export type Cotation = 'A' | 'E' | 'N' | 'NV';

export interface EvaluationItem {
  code: string;
  section: string;
  libelle: string;
  ordre: number;
  cotation: Cotation;
}

/** Évaluation des compétences par grille (lot F) : modifiable et supprimable (journalisé). */
export interface Evaluation {
  id: number;
  travailleur_id: number;
  /** ISO AAAA-MM-JJ. */
  date_evaluation: string;
  grille: string;
  /** Grille incomplète enregistrée en brouillon : ne compte nulle part, pas de PDF. */
  brouillon: boolean;
  created_at: string;
  /** Items cotés (un brouillon peut en avoir moins que la grille). */
  items: EvaluationItem[];
}

/** Logo de l'établissement (base64), pour l'en-tête des PDF. */
export interface LogoEtablissement {
  mime: 'image/png' | 'image/jpeg';
  base64: string;
}

/** Évaluation dont les cotations diffèrent entre ce poste et le fichier (même travailleur, même date). */
export interface ConflitEvaluation {
  cle: string;
  travailleur: string;
  date_evaluation: string;
  resume_actuel: string;
  resume_importe: string;
  empreinte_actuelle: string;
  empreinte_importee: string;
}

export interface ChoixEvaluations {
  evaluationsImportees: string[];
  evaluationsVues: { cle: string; empreinteActuelle: string; empreinteImportee: string }[];
}

/** Dernière évaluation d'un travailleur. */
export interface EvaluationResume {
  travailleur_id: number;
  evaluation_id: number;
  date_evaluation: string;
  /** Libellés des items qui ne sont pas « A » (vide : habilité). */
  non_acquis: string[];
}

export interface CotationSaisie {
  code: string;
  cotation: Cotation;
}

export interface ExportEncryptedResult {
  code: string;
  /** Sauvegarde chiffrée préparée dans le dossier de l'application (identifiant, jamais un chemin). */
  fichier: string;
  /** Taille du fichier chiffré, en octets. */
  taille: number;
  /** Documents référencés en base dont le fichier est introuvable (non exportés). */
  documents_manquants?: number;
  /** Documents trop volumineux (plus de 50 Mo, la limite d'un document) : non exportés. */
  documents_trop_volumineux?: number;
  /** Ces documents, un par ligne : « nom du fichier — élément (taille, raison) ». */
  documents_exclus?: string[];
}

export interface ImportResultExtended {
  travailleurs_added: number;
  appareils_added: number;
  habilitations_added: number;
  /** Habilitations déjà en base dont des dates plus récentes ont été reprises du fichier. */
  habilitations_mises_a_jour: number;
  etablissements_added: number;
  /** Champs d'un établissement existant complétés ou remplacés à l'import. */
  etablissement_champs_modifies: number;
  verifications_added: number;
  controles_added: number;
  /** Appareils du fichier dont le numéro est pris en base par un autre appareil (ou refusés). */
  appareils_non_rattaches: string[];
  /** Appareils nouveaux pour ce poste dont le numéro de série est déjà attribué à un autre appareil du poste (numéro unique sur tout le poste) : ni eux ni leurs lignes liées ne sont importés. */
  appareils_numero_serie_en_double?: string[];
  /** Contrôles, vérifications, affectations et formations de ces appareils, non importés. */
  lignes_non_importees: number;
  /** Contrôles externes planifiés conservés à côté d'un externe réalisé importé (même appareil, même échéance) : « désignation — JJ/MM/AAAA ». */
  externes_planifies_en_double: string[];
  /** Contrôles de la base dont la réalisation contenue dans le fichier n'a pas pu être reportée (date absente, future ou incohérente avec le cycle) : « désignation — type — JJ/MM/AAAA ». */
  controles_a_verifier: string[];
  /** Vérifications de la base reconnues (même horodatage de création, ou VT interne du même jour) dont la date ou les textes ont été modifiés sur l'autre poste (textes contradictoires : ceux de la base gardés, ceux du fichier ajoutés aux observations), ou dont une note n'a pas pu être ajoutée en entier : « désignation — type — JJ/MM/AAAA ». */
  verifications_a_verifier: string[];
  /** Travailleurs du fichier dont le numéro est pris en base par une autre personne (nom, prénom, date de naissance ou identifiant personnel différents, nom corrigé sans identifiant commun), ou refusés : « Prénom Nom ». */
  travailleurs_non_rattaches: string[];
  /** Habilitations, formations et affectations de ces travailleurs, non importées. */
  lignes_travailleurs_non_importees: number;
  /** Lignes liées à un travailleur ou un appareil absent de la liste du fichier, non importées. */
  lignes_orphelines: number;
  /** Appareils du fichier dont les contrôles ou les vérifications dépassent les limites d'un export réel : ces lignes ne sont pas importées. */
  appareils_hors_limites: string[];
  /** Travailleurs dont une date d'habilitation du fichier (invalide, future pour une mise à jour, incohérente) n'a pas été reprise : « Prénom Nom ». */
  dates_non_reprises: string[];
  /** Travailleurs dont un numéro de dosimétrie du fichier (invalide, ou différent de celui déjà saisi ici) n'a pas été repris : « Prénom Nom ». */
  numeros_dosimetrie_non_repris: string[];
  /** Appareils dont la date de mise en service du fichier n'a pas été reprise (date ou année différente ici, ou date du fichier invalide) : libellé de l'appareil, un par appareil. */
  mises_en_service_non_reprises?: string[];
  /** Évaluations des compétences ajoutées (lot F). */
  evaluations_added?: number;
  /** Évaluations de ce poste remplacées par la version du fichier (choisie à l'étape des conflits). */
  evaluations_remplacees?: number;
  /** Évaluations du fichier invalides ou liées à un travailleur non importé. */
  evaluations_non_importees?: number;
  /** Délais d'alerte repris du fichier (H11). */
  delais_modifies?: number;
  /** Formations aux appareils ajoutées (lot G). */
  formations_added?: number;
  /** Formations dont la date du fichier a remplacé celle de ce poste (choisie à l'étape des conflits). */
  formations_remplacees?: number;
  /** Formations du fichier invalides (date absente, invalide ou future) ou en double. */
  formations_non_importees?: number;
  /** Lot H : pannes, préventives et grilles de VT interne ajoutées. */
  pannes_added?: number;
  preventives_added?: number;
  grilles_vt_interne_added?: number;
  /** Pannes, préventives, VT internes de ce poste remplacées par la version du fichier. */
  maintenances_remplacees?: number;
  /** Pannes, préventives, grilles du fichier invalides ou liées à un appareil non importé. */
  maintenances_non_importees?: number;
  /** Grilles de VT interne non importées alors qu'une vérification de ce poste leur correspond (type changé ici, ou grille déjà saisie) : « appareil — VT interne du JJ/MM/AAAA ». */
  grilles_non_rattachees?: string[];
  /** Documents joints (rapports, K-bis…) restaurés, et ceux écartés (invalides, déjà présents ailleurs). */
  documents_added?: number;
  documents_non_importes?: number;
}

/** Champ dont la valeur importée diffère de la valeur actuelle (commands::import_etablissement). */
export interface ChampConflitEtablissement {
  champ: string;
  libelle: string;
  est_date: boolean;
  /** 'enregistrement' / 'irsn' : champs choisis ensemble ; null : champ indépendant. */
  groupe: string | null;
  /** null : champ vide sur ce poste. */
  valeur_actuelle: string | null;
  /** null : le groupe importé n'a pas cette valeur (elle serait effacée). */
  valeur_importee: string | null;
}

export interface ConflitEtablissement {
  etablissement_id: number;
  denomination: string;
  champs: ChampConflitEtablissement[];
}

/** Résultat de `data_import_analyser` (rien n'est écrit). */
export interface AnalyseImport {
  /** Un établissement du fichier attend le choix de l'utilisateur (« Fusionner dans » ou
   *  « Créer une nouvelle entreprise », décision du 08/12/2026) : relancer l'analyse avec les choix. */
  rattachements_requis?: boolean;
  /** Établissements du fichier qu'aucun établissement de ce poste ne porte sous le même nom. */
  etablissements_a_rattacher?: EtablissementARattacher[];
  /** Établissements de ce poste, proposés dans « Fusionner dans ». */
  etablissements_poste?: EtablissementPoste[];
  conflits_etablissement: ConflitEtablissement[];
  /** Appariement vu à l'analyse (une entrée opaque par ligne du fichier : établissement reconnu
   *  et ses valeurs, rattaché, nouveau ou refusé) : renvoyé tel quel à la confirmation, l'import
   *  est refusé s'il a changé depuis. */
  appariement_etablissements: string[];
  /** Délais d'alerte par défaut différents entre ce poste et le fichier (H11). */
  conflits_delais?: ConflitDelai[];
  /** Évaluations dont les cotations diffèrent (même travailleur, même date). */
  conflits_evaluations?: ConflitEvaluation[];
  /** Formations aux appareils dont la date diffère (même travailleur, même appareil ; lot G). */
  conflits_formations?: ConflitFormation[];
  /** Pannes, préventives et VT internes différentes (même appareil, même date ; lot H). */
  conflits_maintenances?: ConflitMaintenance[];
  /** Jour de l'analyse (AAAA-MM-JJ) : renvoyé à la confirmation, les dates futures du fichier
   *  sont écartées par rapport au même jour (confirmation après minuit). */
  jour_analyse?: string;
}

/** Date de formation différente entre ce poste et le fichier (AAAA-MM-JJ). */
export interface ConflitFormation {
  /** `formation:<travailleur_id>:<appareil_id>`. */
  cle: string;
  travailleur: string;
  appareil: string;
  date_actuelle: string;
  date_importee: string;
}

/** Formations dont la date du fichier remplace celle de ce poste, et différences affichées. */
export interface ChoixFormations {
  formationsImportees: string[];
  formationsVues: { cle: string; dateActuelle: string; dateImportee: string }[];
}

/** Délai d'alerte (mois) différent entre ce poste et le fichier. `null` : délai par défaut. */
export interface ConflitDelai {
  /** `config:<item>` ou `travailleur:<id>:<colonne>`. */
  cle: string;
  libelle: string;
  valeur_actuelle: number | null;
  valeur_importee: number | null;
}

/** Délais dont la valeur du fichier remplace celle de ce poste, et différences affichées. */
export interface ChoixDelais {
  delaisImportes: string[];
  delaisVus: { cle: string; valeurActuelle: number | null; valeurImportee: number | null }[];
}

/** Établissement de la sauvegarde sans correspondant par son nom sur ce poste. */
export interface EtablissementARattacher {
  /** Rang dans le fichier, renvoyé dans `Rattachement.ligne`. */
  ligne: number;
  denomination: string;
  siret: string | null;
  /** Établissement de ce poste de même SIRET (simple indication). */
  meme_siret: number | null;
  /** Établissement de ce poste de même nom mais d'un autre SIRET (simple indication). */
  meme_nom: number | null;
}

export interface EtablissementPoste {
  id: number;
  denomination: string;
}

/** Choix de l'utilisateur pour un établissement sans correspondant : exactement l'un des deux. */
export interface Rattachement {
  ligne: number;
  /** « Fusionner dans » cet établissement de ce poste. */
  fusionnerDans?: number;
  /** « Créer une nouvelle entreprise » sous cette dénomination (unique, casse ignorée). */
  denomination?: string;
}

/** Champs pour lesquels l'utilisateur garde la valeur importée (les autres conflits gardent la valeur actuelle). */
export interface ChoixEtablissement {
  etablissementId: number;
  champsImportes: string[];
  /** Différences affichées : si l'établissement a changé depuis l'analyse, l'import est refusé. */
  conflitsVus?: ChampVuEtablissement[];
}

/** Une différence telle qu'affichée à l'étape des conflits. */
export interface ChampVuEtablissement {
  champ: string;
  valeurActuelle: string | null;
  valeurImportee: string | null;
}

// ── Import de travailleurs depuis Excel (lot V) ──────────────────────────────

/** Erreur ou avertissement d'une ligne du fichier : colonne et raison (jamais la valeur). */
export interface MotifLigneImport {
  colonne: string;
  message: string;
}

export type StatutLigneImport = 'a_importer' | 'deja_present' | 'erreur';

/** Ligne de l'aperçu : n° de ligne Excel, nom et prénom lus, statut et motifs. */
export interface LigneApercuImport {
  ligne: number;
  nom: string;
  prenom: string;
  statut: StatutLigneImport;
  erreurs: MotifLigneImport[];
  avertissements: MotifLigneImport[];
  /** Raison d'un travailleur ignoré (déjà présent ou en double dans le fichier). */
  doublon: string | null;
}

/** Résultat de `travailleur_import_excel_analyser` (rien n'est écrit). */
export interface ApercuImportTravailleurs {
  /** Analyse gardée par l'application jusqu'à la confirmation (renvoyée telle quelle). */
  jeton: string;
  etablissement_id: number;
  a_importer: number;
  deja_presents: number;
  erreurs: number;
  lignes: LigneApercuImport[];
}
