import { invoke } from '@tauri-apps/api/core';
import type {
  Etablissement,
  Travailleur,
  Habilitation,
  HabilitationStatus,
  HabilitationConfig,
  FormationAppareil,
  AffectationFormation,
  AFormer,
  ChoixFormations,
  Appareil,
  VerificationTechnique,
  ControleQualite,
  Document,
  ExportEncryptedResult,
  ImportResultExtended,
  AnalyseImport,
  Rattachement,
  ChoixEtablissement,
  ChoixDelais,
  ChoixEvaluations,
  CotationSaisie,
  LogoEtablissement,
  Evaluation,
  EvaluationResume,
  Panne,
  MaintenancePreventive,
  VtInterneGrille,
  GrilleVtSaisie,
  ChoixMaintenances,
  HistoriqueControles,
  ApercuImportTravailleurs,
} from '../types/domain';

/** Tolère une réponse invalide (liste attendue). */
const liste = <T,>(r: T[] | null | undefined): T[] => (Array.isArray(r) ? r : []);

/** Méthodes de connexion (lot W2). */
export interface MethodesConnexion {
  hello: boolean;
  totp: boolean;
  hello_disponible: boolean;
  tpm_disponible: boolean;
  /** Fichier du code TOTP illisible (connexion faite par Windows Hello) : à reconfigurer. */
  totp_illisible?: boolean;
  /**
   * Compteur de tentatives du code TOTP dans le TPM : `a_creer` = à créer avec la confirmation
   * de Windows (`compteurTotpCreer`) avant de configurer ou d'utiliser le code.
   */
  compteur_totp?: 'pret' | 'a_creer' | 'non_conforme' | 'indisponible';
}

/** Rappel de sauvegarde (lot W2). `derniere_sauvegarde` : AAAA-MM-JJ ou null. */
export interface EtatSauvegarde {
  derniere_sauvegarde: string | null;
  jours: number | null;
  modifications: number;
  rappel: boolean;
}

export const api = {
  ping: () => invoke<string>('ping'),

  db: {
    init: () => invoke<void>('init_db'),
  },

  etablissement: {
    list: () => invoke<Etablissement[]>('etablissement_list'),
    get: (id: number) => invoke<Etablissement>('etablissement_get', { id }),
    create: (input: {
      denomination: string;
      statutJuridique?: string | null;
      siret?: string | null;
      adresse?: string | null;
      codePostal?: string | null;
      ville?: string | null;
      telephone?: string | null;
      email?: string | null;
      siteInternet?: string | null;
      kbisChemin?: string | null;
    }) => invoke<number>('etablissement_create', input),
    update: (input: {
      id: number;
      denomination: string;
      statutJuridique?: string | null;
      siret?: string | null;
      adresse?: string | null;
      codePostal?: string | null;
      ville?: string | null;
      telephone?: string | null;
      email?: string | null;
      siteInternet?: string | null;
      kbisChemin?: string | null;
      /** Numéro d'enregistrement et inventaire IRSN, enregistrés dans la même transaction. */
      echeances?: {
        numeroEnregistrement: string | null;
        enregistrementDateEcheance: string | null;
        irsnDateEnvoi: string | null;
        irsnDateEcheance: string | null;
      } | null;
    }) => invoke<void>('etablissement_update', input),
    /** Numéro d'enregistrement et inventaire IRSN (sans toucher aux autres champs). */
    updateEcheances: (input: {
      id: number;
      numeroEnregistrement: string | null;
      enregistrementDateEcheance: string | null;
      irsnDateEnvoi: string | null;
      irsnDateEcheance: string | null;
    }) => invoke<void>('etablissement_update_echeances', input),
    /** Supprime l'établissement et TOUTES ses données (lot T). `confirmation` : la dénomination
     *  tapée par l'utilisateur (« SUPPRIMER » si l'établissement n'a pas de nom), vérifiée côté Rust. */
    delete: (id: number, confirmation: string) => invoke<void>('etablissement_delete', { id, confirmation }),
    /** Logo de l'en-tête des PDF, stocké dans la base chiffrée (PNG ou JPEG, 512 Ko au plus). */
    logoGet: (etablissementId: number) => invoke<LogoEtablissement | null>('etablissement_logo_get', { etablissementId }),
    logoSet: (etablissementId: number, fileB64: string) => invoke<void>('etablissement_logo_set', { etablissementId, fileB64 }),
    logoDelete: (etablissementId: number) => invoke<void>('etablissement_logo_delete', { etablissementId }),
  },

  travailleur: {
    list: (etablissementId: number) => invoke<Travailleur[]>('travailleur_list', { etablissementId }),
    get: (id: number) => invoke<Travailleur>('travailleur_get', { id }),
    create: (input: {
      etablissementId: number;
      nom: string;
      prenom: string;
      sexe?: string | null;
      dateNaissance?: string | null;
      lieuNaissance?: string | null;
      paysNaissance?: string | null;
      fonction?: string | null;
      dateDebutActivite?: string | null;
      categorieReglementaire?: string | null;
      numeroAdeliRpps?: string | null;
      email?: string | null;
      telephone?: string | null;
      numeroSecuriteSociale?: string | null;
      numeroPorteurDosimetriePassive?: string | null;
      numeroSuiviMedical?: string | null;
      numeroDosimetrieOperationnelle?: string | null;
    }) => invoke<number>('travailleur_create', input),
    update: (input: {
      id: number;
      etablissementId: number;
      nom: string;
      prenom: string;
      sexe?: string | null;
      dateNaissance?: string | null;
      lieuNaissance?: string | null;
      paysNaissance?: string | null;
      fonction?: string | null;
      dateDebutActivite?: string | null;
      categorieReglementaire?: string | null;
      numeroAdeliRpps?: string | null;
      email?: string | null;
      telephone?: string | null;
      numeroSecuriteSociale?: string | null;
      // Mise à jour complète : les numéros de dosimétrie sont toujours envoyés (null = effacé),
      // jamais omis par oubli (un appelant partiel effacerait ceux saisis dans l'habilitation).
      numeroPorteurDosimetriePassive: string | null;
      numeroSuiviMedical?: string | null;
      numeroDosimetrieOperationnelle: string | null;
    }) => invoke<void>('travailleur_update', input),
    delete: (id: number) => invoke<void>('travailleur_delete', { id }),
    /**
     * Lot V : choix d'un classeur Excel (.xlsx ou .xls) au modèle fixe puis analyse pour l'établissement
     * actif (rien n'est écrit). `null` : choix du fichier annulé.
     */
    importExcelAnalyser: (etablissementId: number) =>
      invoke<ApercuImportTravailleurs | null>('travailleur_import_excel_analyser', { etablissementId }),
    /** Écrit les travailleurs de l'analyse (refait sur la base) ; renvoie le nombre importé. */
    importExcelAppliquer: (input: { jeton: string; etablissementId: number; attendus: number }) =>
      invoke<number>('travailleur_import_excel_appliquer', input),
    /** Abandon de l'aperçu : l'analyse gardée par l'application est effacée. */
    importExcelAbandonner: () => invoke<void>('travailleur_import_excel_abandonner'),
    /** Enregistre le modèle vide (.xlsx) ; `false` si l'enregistrement est annulé. */
    importExcelModele: () => invoke<boolean>('travailleur_import_excel_modele'),
  },

  habilitation: {
    compute: (travailleurId: number) =>
      invoke<HabilitationStatus>('habilitation_compute', { travailleurId }),
    update: (input: {
      travailleurId: number;
      formationRpTravailleursDate?: string | null;
      formationRpPatientsDate?: string | null;
      visiteMedicaleDate?: string | null;
      visiteMedicaleDureeMois?: number | null;
      visiteMedicaleDatePeremption?: string | null;
      delaiAlerteFormationRpTrav?: number | null;
      delaiAlerteFormationRpPat?: number | null;
      delaiAlerteVisiteMed?: number | null;
    }) =>
      invoke<void>('habilitation_update', {
        travailleurId: input.travailleurId,
        formationRpTravailleursDate: input.formationRpTravailleursDate,
        formationRpPatientsDate: input.formationRpPatientsDate,
        visiteMedicaleDate: input.visiteMedicaleDate,
        visiteMedicaleDureeMois: input.visiteMedicaleDureeMois,
        visiteMedicaleDatePeremption: input.visiteMedicaleDatePeremption,
        delaiAlerteFormationRpTrav: input.delaiAlerteFormationRpTrav,
        delaiAlerteFormationRpPat: input.delaiAlerteFormationRpPat,
        delaiAlerteVisiteMed: input.delaiAlerteVisiteMed,
      }),
    /**
     * Inscription à une dosimétrie (sans échéance), définitive (décision E3 : pas de retour à
     * « Non inscrit ») : date d'inscription obligatoire ; date et numéro du travailleur enregistrés ensemble
     * (passive : n° porteur chez le fournisseur ; opérationnelle : n° de l'application).
     * `numero` absent = numéro inchangé ; chaîne vide = numéro effacé.
     */
    setDosimetrie: (input: {
      travailleurId: number;
      typeDosimetrie: 'passive' | 'operationnelle';
      dateInscription: string;
      numero?: string;
    }) =>
      invoke<void>('habilitation_dosimetrie_set', {
        travailleurId: input.travailleurId,
        typeDosimetrie: input.typeDosimetrie,
        dateInscription: input.dateInscription,
        ...(input.numero === undefined ? {} : { numero: input.numero }),
      }),
    getForTravailleur: (travailleurId: number) =>
      invoke<Habilitation>('habilitation_get_for_travailleur', { travailleurId }),
    /** Délais d'alerte par défaut de l'établissement (lot T : propres à chaque établissement). */
    getConfig: (etablissementId: number) =>
      invoke<HabilitationConfig[]>('habilitation_config_get', { etablissementId }),
    propagateAlerte: (input: {
      etablissementId: number;
      itemType: string;
      delaiMois: number;
      scope: 'all' | 'default';
    }) =>
      invoke<void>('habilitation_alerte_propagate', {
        etablissementId: input.etablissementId,
        itemType: input.itemType,
        delaiMois: input.delaiMois,
        scope: input.scope,
      }),
  },

  /** Formation aux appareils (lot G) : une date permanente par travailleur et appareil. */
  formation: {
    /** Enregistre (ou remplace) la date de plusieurs travailleurs à un appareil, en une fois ;
     *  un appareil non assigné leur est assigné. Date AAAA-MM-JJ, jamais dans le futur. */
    set: (input: { travailleurIds: number[]; appareilId: number; dateFormation: string }) =>
      invoke<void>('formation_set', input),
    /** Efface la date : l'appareil, s'il est assigné, repasse « À former ». */
    delete: (travailleurId: number, appareilId: number) =>
      invoke<void>('formation_delete', { travailleurId, appareilId }),
    /** Toutes les dates du travailleur (appareils assignés ou non). */
    listForTravailleur: (travailleurId: number) =>
      invoke<FormationAppareil[] | null>('formation_list_for_travailleur', { travailleurId }).then((r) => (Array.isArray(r) ? r : [])),
    /** Travailleurs affectés à l'appareil, avec leur date (`null` : « À former »). */
    listForAppareil: (appareilId: number) =>
      invoke<AffectationFormation[] | null>('formation_list_for_appareil', { appareilId }).then((r) => (Array.isArray(r) ? r : [])),
    /** Appareils assignés sans date de formation, tous travailleurs confondus. */
    aFormer: (etablissementId: number) => invoke<AFormer[] | null>('formation_a_former', { etablissementId }).then((r) => (Array.isArray(r) ? r : [])),
    /** Nombre de formations supprimées avec l'appareil (confirmation de suppression). */
    countForAppareil: (appareilId: number) => invoke<number>('formation_count_for_appareil', { appareilId }),
  },

  /** Évaluation des compétences par grille (lot F) : historique, une par travailleur et par date. */
  evaluation: {
    /** `brouillon` : grille incomplète permise, hors statut et compteurs. */
    create: (input: { travailleurId: number; dateEvaluation: string; items: CotationSaisie[]; brouillon: boolean }) =>
      invoke<Evaluation>('evaluation_create', input),
    update: (input: { id: number; dateEvaluation: string; items: CotationSaisie[]; brouillon: boolean }) =>
      invoke<Evaluation>('evaluation_update', input),
    delete: (id: number) => invoke<void>('evaluation_delete', { id }),
    listForTravailleur: (travailleurId: number) =>
      invoke<Evaluation[] | null>('evaluation_list_for_travailleur', { travailleurId }).then((r) => (Array.isArray(r) ? r : [])),
    /** Dernière évaluation de chaque travailleur évalué. */
    dernieres: (etablissementId: number) => invoke<EvaluationResume[] | null>('evaluation_dernieres', { etablissementId }).then((r) => (Array.isArray(r) ? r : [])),
    /** Enregistre le PDF (généré localement) à l'emplacement choisi dans la fenêtre
     *  d'enregistrement ; `false` si l'utilisateur a annulé. */
    pdfEnregistrer: (input: { evaluationId: number; nomFichier: string; fileB64: string }) =>
      invoke<boolean>('evaluation_pdf_enregistrer', input),
  },

  appareil: {
    list: (etablissementId: number) => invoke<Appareil[]>('appareil_list', { etablissementId }),
    get: (id: number) => invoke<Appareil>('appareil_get', { id }),
    create: (input: {
      etablissementId: number;
      designation: string;
      marque?: string | null;
      modele?: string | null;
      numeroSerie?: string | null;
      type?: string | null;
      /** Date de mise en service AAAA-MM-JJ (l'année en est déduite par le backend). */
      dateMiseEnService?: string | null;
      lieuUtilisation?: string | null;
      utilisationPartagee: number;
      tensionNominaleKv?: number | null;
      intensiteMaximaleMa?: number | null;
    }) => invoke<number>('appareil_create', input),
    update: (input: {
      id: number;
      etablissementId: number;
      designation: string;
      marque?: string | null;
      modele?: string | null;
      numeroSerie?: string | null;
      type?: string | null;
      dateMiseEnService?: string | null;
      lieuUtilisation?: string | null;
      utilisationPartagee: number;
      tensionNominaleKv?: number | null;
      intensiteMaximaleMa?: number | null;
    }) => invoke<void>('appareil_update', input),
    delete: (id: number) => invoke<void>('appareil_delete', { id }),
  },

  verification: {
    list: (etablissementId: number) => invoke<VerificationTechnique[]>('verification_list', { etablissementId }),
    get: (id: number) => invoke<VerificationTechnique>('verification_get', { id }),
    create: (input: {
      appareilId: number;
      type: string;
      dateRealisation: string;
      realisePar?: string | null;
      organisme?: string | null;
      observations?: string | null;
    }) => invoke<number>('verification_create', input),
    update: (input: {
      id: number;
      appareilId: number;
      type: string;
      dateRealisation: string;
      realisePar?: string | null;
      organisme?: string | null;
      observations?: string | null;
    }) => invoke<void>('verification_update', input),
    delete: (id: number) => invoke<void>('verification_delete', { id }),
  },

  controleQualite: {
    list: (etablissementId: number) => invoke<ControleQualite[]>('controle_qualite_list', { etablissementId }),
    get: (id: number) =>
      invoke<ControleQualite>('controle_qualite_get', { id }),
    create: (input: {
      appareilId: number;
      type: string;
      dateRealisation?: string | null;
      dateEcheance: string;
      controleExterneId?: number | null;
      organisme?: string | null;
      realisePar?: string | null;
      statut: string;
      observations?: string | null;
    }) => invoke<number>('controle_qualite_create', input),
    update: (input: {
      id: number;
      appareilId: number;
      type: string;
      dateRealisation?: string | null;
      dateEcheance: string;
      controleExterneId?: number | null;
      organisme?: string | null;
      realisePar?: string | null;
      statut: string;
      observations?: string | null;
    }) => invoke<void>('controle_qualite_update', input),
    delete: (id: number) => invoke<void>('controle_qualite_delete', { id }),
  },

  /** Pannes des appareils (lot H) : sans échéance, plusieurs par jour possibles. */
  panne: {
    list: (etablissementId: number) => invoke<Panne[] | null>('panne_list', { etablissementId }).then(liste),
    create: (input: { appareilId: number; typePanne: string; datePanne: string; constat: string }) =>
      invoke<number>('panne_create', input),
    update: (input: { id: number; typePanne: string; datePanne: string; constat: string }) =>
      invoke<void>('panne_update', input),
    /** Supprime aussi son bon d'intervention (ligne et fichier). */
    delete: (id: number) => invoke<void>('panne_delete', { id }),
  },

  /** Maintenances préventives des appareils (lot H). */
  preventive: {
    list: (etablissementId: number) => invoke<MaintenancePreventive[] | null>('preventive_list', { etablissementId }).then(liste),
    create: (input: { appareilId: number; dateMaintenance: string; constat?: string | null; intervenant?: string | null }) =>
      invoke<number>('preventive_create', input),
    update: (input: { id: number; dateMaintenance: string; constat?: string | null; intervenant?: string | null }) =>
      invoke<void>('preventive_update', input),
    delete: (id: number) => invoke<void>('preventive_delete', { id }),
  },

  /** Vérification technique interne saisie avec la grille (lot H). */
  vtInterne: {
    list: (etablissementId: number) => invoke<VtInterneGrille[] | null>('vt_interne_grille_list', { etablissementId }).then(liste),
    /** Crée la vérification interne et sa grille ; renvoie l'id de la vérification. */
    create: (appareilId: number, grille: GrilleVtSaisie, observations: string | null = null) =>
      invoke<number>('vt_interne_grille_create', { appareilId, grille, observations }),
    /** Observations : remplacent celles de la vérification (null : effacées). */
    update: (verificationId: number, grille: GrilleVtSaisie, observations: string | null) =>
      invoke<void>('vt_interne_grille_update', { verificationId, grille, observations }),
    /** « Marquer comme fait » un item AR (date AAAA-MM-JJ, commentaire facultatif). */
    arFait: (input: { itemId: number; date: string; commentaire?: string | null }) =>
      invoke<void>('vt_interne_ar_fait', { itemId: input.itemId, date: input.date, commentaire: input.commentaire ?? null }),
    /** Enregistre le PDF de la grille là où l'utilisateur le choisit ; `false` s'il annule. */
    pdfEnregistrer: (input: { verificationId: number; nomFichier: string; fileB64: string }) =>
      invoke<boolean>('vt_interne_pdf_enregistrer', input),
  },

  /** Historique des contrôles des appareils (lot R), lecture seule. */
  historique: {
    /** Tous les appareils de l'établissement, ou seulement `appareilId` (onglet de la fiche). */
    get: (etablissementId: number, appareilId: number | null = null) =>
      invoke<HistoriqueControles>('historique_controles', { etablissementId, appareilId }),
    /** Enregistre le PDF de l'historique là où l'utilisateur le choisit ; `false` s'il annule. */
    pdfEnregistrer: (input: { nomFichier: string; fileB64: string }) =>
      invoke<boolean>('historique_pdf_enregistrer', input),
  },

  document: {
    list: (etablissementId: number) => invoke<Document[]>('document_list', { etablissementId }),
    get: (id: number) => invoke<Document>('document_get', { id }),
    upload: (input: {
      entityType: string;
      entityId: number;
      typeDocument: string;
      nomFichier: string;
      sourcePath: string;
    }) => invoke<Document>('document_upload', input),
    delete: (id: number) => invoke<void>('document_delete', { id }),
    listForEntity: (entityType: string, entityId: number) =>
      invoke<Document[]>('document_list_for_entity', { entityType, entityId }),
    pickAndUpload: (input: {
      entityType: string;
      entityId: number;
      typeDocument: string;
      replaceDocumentId: number | null;
    }) => invoke<Document | null>('document_pick_and_upload', input),
    open: (id: number) => invoke<void>('document_open', { id }),
    /** « Enregistrer sous… » : copie le document là où l'utilisateur le choisit ; `false` s'il annule. */
    saveAs: (id: number) => invoke<boolean>('document_save_as', { id }),
  },

  data: {
    /** Prépare la sauvegarde chiffrée (dossier de l'application) : code et identifiant du fichier. */
    exportEncrypted: () =>
      invoke<ExportEncryptedResult>('data_export_encrypted'),
    /** Enregistre la sauvegarde préparée à l'emplacement choisi (`choose_save_path`). */
    saveExportFile: (input: { fichier: string; destPath: string }) =>
      invoke<string>('save_export_file', { fichier: input.fichier, destPath: input.destPath }),
    /** Fenêtre d'export fermée : sauvegarde préparée supprimée. */
    abandonnerExport: (fichier: string) => invoke<void>('data_export_abandonner', { fichier }),
    /** Début de la transmission du fichier à importer (par morceaux) : identifiant du fichier. */
    importFichierDebut: () => invoke<string>('data_import_fichier_debut'),
    /** Morceau suivant du fichier à importer (base64, 4 Mo au plus avant encodage). */
    importFichierAjouter: (input: { fichier: string; morceau: string }) =>
      invoke<void>('data_import_fichier_ajouter', { fichier: input.fichier, morceau: input.morceau }),
    /** Fichier transmis supprimé (fenêtre fermée, autre fichier choisi). */
    importFichierAbandonner: (fichier: string) => invoke<void>('data_import_fichier_abandonner', { fichier }),
    /** Première étape de l'import : conflits avec l'établissement existant (rien n'est écrit). */
    analyseImport: (input: { fichier: string; code: string; rattachements?: Rattachement[] }) =>
      invoke<AnalyseImport>('data_import_analyser', {
        fichier: input.fichier,
        code: input.code,
        // Choix des établissements sans correspondant (deuxième analyse) ; absent : première analyse.
        rattachements: input.rattachements ?? null,
      }),
    importEncrypted: (input: {
      /** Fichier transmis (`importFichierDebut`). */
      fichier: string;
      code: string;
      choixEtablissement?: ChoixEtablissement[];
      /** `AnalyseImport.appariement_etablissements` (obligatoire) : refus si l'appariement a changé depuis. */
      appariementVu: string[];
      /** Délais d'alerte du fichier choisis à l'étape des conflits (H11). */
      choixDelais?: ChoixDelais;
      /** Évaluations du fichier choisies à l'étape des conflits. */
      choixEvaluations?: ChoixEvaluations;
      /** Formations aux appareils du fichier choisies à l'étape des conflits (lot G). */
      choixFormations?: ChoixFormations;
      /** Pannes, préventives et VT internes du fichier choisies à l'étape des conflits (lot H). */
      choixMaintenances?: ChoixMaintenances;
      /** `AnalyseImport.jour_analyse` : jour de référence des dates futures. */
      jourAnalyse?: string;
      /** Choix des établissements sans correspondant, les mêmes qu'à la dernière analyse. */
      rattachements?: Rattachement[];
    }) =>
      invoke<ImportResultExtended>('data_import_encrypted', {
        fichier: input.fichier,
        code: input.code,
        choixEtablissement: input.choixEtablissement ?? [],
        appariementVu: input.appariementVu,
        choixDelais: input.choixDelais ?? { delaisImportes: [], delaisVus: [] },
        choixEvaluations: input.choixEvaluations ?? { evaluationsImportees: [], evaluationsVues: [] },
        choixFormations: input.choixFormations ?? { formationsImportees: [], formationsVues: [] },
        choixMaintenances: input.choixMaintenances ?? { maintenancesImportees: [], maintenancesVues: [] },
        jourAnalyse: input.jourAnalyse ?? null,
        rattachements: input.rattachements ?? [],
      }),
  },

  /** Méthodes de connexion sous Windows (lot W2) : Windows Hello et code TOTP. */
  connexion: {
    /** Méthodes actives et disponibles (aucun secret). */
    methodes: () => invoke<MethodesConnexion>('methodes_connexion'),
    /** Connexion par Windows Hello (demande Hello), puis ouverture de la base. */
    helloLogin: () => invoke<void>('hello_login'),
    /** Confirmation par une méthode active, exigée avant d'ajouter, retirer ou reconfigurer une méthode. */
    confirmer: (methode: 'hello' | 'totp', code?: string) =>
      invoke<void>('connexion_confirmer', { methode, code: code ?? null }),
    /** Active Windows Hello ; rend vrai si l'attestation de la clé n'a pas pu être vérifiée. */
    helloActiver: () => invoke<boolean>('hello_activer'),
    helloRetirer: () => invoke<void>('hello_retirer'),
    /** Crée le compteur de tentatives du TPM (Windows demande une confirmation, invite UAC). */
    compteurTotpCreer: () => invoke<void>('compteur_totp_creer'),
  },

  parametres: {
    sauvegardeEtat: () => invoke<EtatSauvegarde>('sauvegarde_etat'),
    /** Vrai si la fenêtre est exclue des captures d'écran (réglage par défaut, lot W5). */
    capturesEcranEtat: () => invoke<boolean>('captures_ecran_etat'),
    /** Exclut (`true`) ou autorise les captures d'écran ; rend l'état appliqué et enregistré. */
    capturesEcranDefinir: (exclure: boolean) => invoke<boolean>('captures_ecran_definir', { exclure }),
  },

  macAuth: {
    available: () => invoke<boolean>('mac_auth_available'),
    start: () => invoke<void>('mac_auth_start'),
    activate: () => invoke<void>('mac_se_activate'),
  },

  reinitialisation: {
    /** Efface toutes les données du Mac (sans authentification) ; `confirmation` doit valoir EFFACER. */
    executer: (confirmation: string) => invoke<void>('reinitialiser_application', { confirmation }),
  },

  startup: {
    /** Ouvre la base au démarrage (mode legacy) ; peut attendre une demande d'accès au trousseau. */
    openDb: () => invoke<void>('startup_open_db'),
  },

  totpAuth: {
    available: () => invoke<boolean>('totp_available'),
    setupStart: () => invoke<string>('totp_setup_start'),
    setupConfirm: (code: string) => invoke<void>('totp_setup_confirm', { code }),
    login: (code: string) => invoke<void>('totp_login', { code }),
    revoke: () => invoke<void>('totp_revoke'),
    sessionCheck: () => invoke<{ authenticated: boolean }>('session_check'),
    logout: () => invoke<void>('logout'),
  },

  travailleurAppareil: {
    list: (travailleurId: number) =>
      invoke<number[]>('travailleur_appareil_list', { travailleurId }),
    add: (travailleurId: number, appareilId: number) =>
      invoke<void>('travailleur_appareil_add', { travailleurId, appareilId }),
    remove: (travailleurId: number, appareilId: number) =>
      invoke<void>('travailleur_appareil_remove', { travailleurId, appareilId }),
  },
};
