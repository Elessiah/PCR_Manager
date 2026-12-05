use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Etablissement {
    pub id: i64,
    pub denomination: String,
    pub statut_juridique: Option<String>,
    pub siret: Option<String>,
    pub adresse: Option<String>,
    pub code_postal: Option<String>,
    pub ville: Option<String>,
    pub telephone: Option<String>,
    pub email: Option<String>,
    pub site_internet: Option<String>,
    pub kbis_chemin: Option<String>,
    pub created_at: String,
    pub updated_at: String,
    /// Numéro d'enregistrement (déclaration / enregistrement ASN) et son échéance (ISO).
    pub numero_enregistrement: Option<String>,
    pub enregistrement_date_echeance: Option<String>,
    /// Inventaire IRSN : date d'envoi et date d'échéance (ISO).
    pub irsn_date_envoi: Option<String>,
    pub irsn_date_echeance: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Travailleur {
    pub id: i64,
    pub etablissement_id: i64,
    pub nom: String,
    pub prenom: String,
    pub sexe: Option<String>,
    pub date_naissance: Option<String>,
    pub lieu_naissance: Option<String>,
    pub pays_naissance: Option<String>,
    pub fonction: Option<String>,
    pub date_debut_activite: Option<String>,
    pub categorie_reglementaire: Option<String>,
    pub numero_adeli_rpps: Option<String>,
    pub email: Option<String>,
    pub telephone: Option<String>,
    pub numero_securite_sociale: Option<String>,
    pub numero_porteur_dosimetrie_passive: Option<String>,
    pub numero_suivi_medical: Option<String>,
    /// Numéro attribué au travailleur par l'application de dosimétrie opérationnelle (lot E).
    pub numero_dosimetrie_operationnelle: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

/// Miroir 1:1 de la table `habilitation`. Pas encore exposé via une commande
/// CRUD dédiée (l'app ne consomme que `HabilitationStatus` calculé), mais on
/// garde la struct comme contrat stable pour de futures lectures détaillées
/// et la sérialisation côté frontend.
#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Habilitation {
    pub id: i64,
    pub travailleur_id: i64,
    pub dosimetrie_passive_date: Option<String>,
    pub dosimetrie_operationnelle_date: Option<String>,
    pub formation_rp_travailleurs_date: Option<String>,
    pub formation_rp_patients_date: Option<String>,
    pub visite_medicale_date: Option<String>,
    pub visite_medicale_date_peremption: Option<String>,
    pub visite_medicale_duree_mois: Option<i64>,
    pub updated_at: String,
    pub delai_alerte_dosimetrie_passive: Option<i64>,
    pub delai_alerte_dosimetrie_op: Option<i64>,
    pub delai_alerte_formation_rp_trav: Option<i64>,
    pub delai_alerte_formation_rp_pat: Option<i64>,
    pub delai_alerte_visite_med: Option<i64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HabilitationConfig {
    pub item_type: String,
    pub delai_alerte_mois: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompetenceRef {
    pub id: i64,
    pub libelle: String,
    pub ordre: i64,
    pub description: Option<String>,
    pub propre_appareil: i64,
    pub duree_validite_mois: Option<i64>,
    pub duree_alerte_mois: i64,
}

/// Lien « compétence propre à l'appareil requise pour cet appareil » (table appareil_competence_ref).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppareilCompetenceLink {
    pub appareil_id: i64,
    pub competence_ref_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompetenceTravailleur {
    pub id: i64,
    pub travailleur_id: i64,
    pub appareil_id: i64,
    pub competence_ref_id: i64,
    pub date_validation: Option<String>,
    pub validated: i64,
    pub date_peremption: Option<String>,
    /// Appareil encore affecté au travailleur et exigeant encore la compétence (calculé, non stocké).
    pub requis: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Appareil {
    pub id: i64,
    pub etablissement_id: i64,
    pub designation: String,
    pub marque: Option<String>,
    pub modele: Option<String>,
    pub numero_serie: Option<String>,
    pub type_: Option<String>,
    pub annee_mise_en_service: Option<i64>,
    pub lieu_utilisation: Option<String>,
    pub utilisation_partagee: i64,
    pub tension_nominale_kv: Option<f64>,
    pub intensite_maximale_ma: Option<f64>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VerificationTechnique {
    pub id: i64,
    pub appareil_id: i64,
    pub type_: String,
    pub date_realisation: String,
    pub realise_par: Option<String>,
    pub organisme: Option<String>,
    pub observations: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ControleQualite {
    pub id: i64,
    pub appareil_id: i64,
    pub type_: String,
    pub date_realisation: Option<String>,
    pub date_echeance: String,
    pub controle_externe_id: Option<i64>,
    pub organisme: Option<String>,
    pub realise_par: Option<String>,
    pub statut: String,
    pub observations: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Document {
    pub id: i64,
    pub entity_type: String,
    pub entity_id: i64,
    pub type_document: String,
    pub nom_fichier: String,
    pub chemin_relatif: String,
    pub uploaded_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HabilitationStatus {
    pub statut: String,
    pub details: HabilitationDetails,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HabilitationDetails {
    pub formation_rp_ok: bool,
    pub formation_rp_patients_ok: bool,
    pub dosimetries_ok: bool,
    pub competences_ok: bool,
    pub visite_med_ok: bool,
}

#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TravailleurAppareil {
    pub id: i64,
    pub travailleur_id: i64,
    pub appareil_id: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompetenceTravailleurGeneral {
    pub id: i64,
    pub travailleur_id: i64,
    pub competence_ref_id: i64,
    pub date_validation: Option<String>,
    pub date_peremption: Option<String>,
    pub validated: i64,
    /// Compétence encore générale et travailleur affecté à au moins un appareil (calculé).
    #[serde(default)]
    pub requis: bool,
}
