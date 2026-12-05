import { invoke } from '@tauri-apps/api/core';
import type {
  Etablissement,
  Travailleur,
  Habilitation,
  HabilitationStatus,
  HabilitationConfig,
  AppareilCompetenceLink,
  CompetenceRef,
  CompetenceTravailleur,
  Appareil,
  VerificationTechnique,
  ControleQualite,
  Document,
  ExportEncryptedResult,
  ImportResultExtended,
  AnalyseImport,
  ChoixEtablissement,
  ChoixDelais,
  ChoixEvaluations,
  CotationSaisie,
  LogoEtablissement,
  Evaluation,
  EvaluationResume,
} from '../types/domain';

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
    delete: (id: number) => invoke<void>('etablissement_delete', { id }),
    /** Logo de l'en-tête des PDF, stocké dans la base chiffrée (PNG ou JPEG, 512 Ko au plus). */
    logoGet: (etablissementId: number) => invoke<LogoEtablissement | null>('etablissement_logo_get', { etablissementId }),
    logoSet: (etablissementId: number, fileB64: string) => invoke<void>('etablissement_logo_set', { etablissementId, fileB64 }),
    logoDelete: (etablissementId: number) => invoke<void>('etablissement_logo_delete', { etablissementId }),
  },

  travailleur: {
    list: () => invoke<Travailleur[]>('travailleur_list'),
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
    getConfig: () =>
      invoke<HabilitationConfig[]>('habilitation_config_get'),
    propagateAlerte: (input: {
      itemType: string;
      delaiMois: number;
      scope: 'all' | 'default';
    }) =>
      invoke<void>('habilitation_alerte_propagate', {
        itemType: input.itemType,
        delaiMois: input.delaiMois,
        scope: input.scope,
      }),
  },

  competence: {
    list: () => invoke<CompetenceRef[]>('competence_list'),
    refCreate: (input: {
      libelle: string;
      ordre: number;
      description?: string | null;
      propreAppareil: number;
      dureeValiditeMois?: number | null;
      dureeAlerteMois: number;
    }) =>
      invoke<CompetenceRef>('competence_ref_create', {
        libelle: input.libelle,
        ordre: input.ordre,
        description: input.description,
        propreAppareil: input.propreAppareil,
        dureeValiditeMois: input.dureeValiditeMois,
        dureeAlerteMois: input.dureeAlerteMois,
      }),
    refUpdate: (input: {
      id: number;
      libelle: string;
      ordre: number;
      description?: string | null;
      propreAppareil: number;
      dureeValiditeMois?: number | null;
      dureeAlerteMois: number;
    }) =>
      invoke<void>('competence_ref_update', {
        id: input.id,
        libelle: input.libelle,
        ordre: input.ordre,
        description: input.description,
        propreAppareil: input.propreAppareil,
        dureeValiditeMois: input.dureeValiditeMois,
        dureeAlerteMois: input.dureeAlerteMois,
      }),
    refDelete: (id: number) => invoke<void>('competence_ref_delete', { id }),
    set: (input: {
      travailleurId: number;
      appareilId: number;
      competenceRefId: number;
      dateValidation?: string | null;
      validated: number;
    }) => invoke<void>('competence_set', input),
    getForTravailleur: (travailleurId: number) =>
      invoke<CompetenceTravailleur[]>('competence_get_for_travailleur', {
        travailleurId,
      }),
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
    dernieres: () => invoke<EvaluationResume[] | null>('evaluation_dernieres').then((r) => (Array.isArray(r) ? r : [])),
    /** Enregistre le PDF (généré localement) à l'emplacement choisi dans la fenêtre
     *  d'enregistrement ; `false` si l'utilisateur a annulé. */
    pdfEnregistrer: (input: { evaluationId: number; nomFichier: string; fileB64: string }) =>
      invoke<boolean>('evaluation_pdf_enregistrer', input),
  },

  appareil: {
    list: () => invoke<Appareil[]>('appareil_list'),
    get: (id: number) => invoke<Appareil>('appareil_get', { id }),
    create: (input: {
      etablissementId: number;
      designation: string;
      marque?: string | null;
      modele?: string | null;
      numeroSerie?: string | null;
      type?: string | null;
      anneeMiseEnService?: number | null;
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
      anneeMiseEnService?: number | null;
      lieuUtilisation?: string | null;
      utilisationPartagee: number;
      tensionNominaleKv?: number | null;
      intensiteMaximaleMa?: number | null;
    }) => invoke<void>('appareil_update', input),
    delete: (id: number) => invoke<void>('appareil_delete', { id }),
    competenceAdd: (appareilId: number, competenceRefId: number) =>
      invoke<void>('appareil_competence_add', { appareilId, competenceRefId }),
    competenceRemove: (appareilId: number, competenceRefId: number) =>
      invoke<void>('appareil_competence_remove', { appareilId, competenceRefId }),
    /** Ajouts et retraits d'appareils concernés par une compétence, en une seule transaction. Un retrait
     *  conserve les validations des travailleurs (plus exigées, retrouvées si l'appareil est recoché). */
    competenceUpdateLinks: (competenceRefId: number, ajouts: number[], retraits: number[]) =>
      invoke<void>('appareil_competence_update_links', { competenceRefId, ajouts, retraits }),
    competenceList: (appareilId: number) =>
      invoke<number[]>('appareil_competence_list', { appareilId }),
    /** Tous les liens appareil ↔ compétence requise (gérés depuis la page Compétences). */
    competenceLinks: () =>
      invoke<AppareilCompetenceLink[]>('appareil_competence_links'),
  },

  verification: {
    list: () => invoke<VerificationTechnique[]>('verification_list'),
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
    list: () => invoke<ControleQualite[]>('controle_qualite_list'),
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

  document: {
    list: () => invoke<Document[]>('document_list'),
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
  },

  data: {
    exportEncrypted: () =>
      invoke<ExportEncryptedResult>('data_export_encrypted'),
    /** Première étape de l'import : conflits avec l'établissement existant (rien n'est écrit). */
    analyseImport: (input: { fileB64: string; code: string }) =>
      invoke<AnalyseImport>('data_import_analyser', {
        fileB64: input.fileB64,
        code: input.code,
      }),
    importEncrypted: (input: {
      fileB64: string;
      code: string;
      choixEtablissement?: ChoixEtablissement[];
      /** `AnalyseImport.appariement_etablissements` (obligatoire) : refus si l'appariement a changé depuis. */
      appariementVu: string[];
      /** Délais d'alerte du fichier choisis à l'étape des conflits (H11). */
      choixDelais?: ChoixDelais;
      /** Évaluations du fichier choisies à l'étape des conflits. */
      choixEvaluations?: ChoixEvaluations;
    }) =>
      invoke<ImportResultExtended>('data_import_encrypted', {
        fileB64: input.fileB64,
        code: input.code,
        choixEtablissement: input.choixEtablissement ?? [],
        appariementVu: input.appariementVu,
        choixDelais: input.choixDelais ?? { delaisImportes: [], delaisVus: [] },
        choixEvaluations: input.choixEvaluations ?? { evaluationsImportees: [], evaluationsVues: [] },
      }),
  },

  macAuth: {
    available: () => invoke<boolean>('mac_auth_available'),
    start: () => invoke<void>('mac_auth_start'),
    activate: () => invoke<void>('mac_se_activate'),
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
