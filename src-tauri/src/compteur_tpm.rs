//! Compteur monotone du TPM 2.0 (index NV de type compteur) pour les échecs du code TOTP (lot W2,
//! décision utilisateur du 15/12/2026).
//!
//! Un compteur NV du TPM ne peut qu'augmenter : remettre un ancien fichier, supprimer un fichier
//! ou rendre le dossier impossible à écrire ne le fait jamais reculer. Supprimer l'index et le
//! recréer ne le remet pas non plus à zéro : le TPM donne à un nouveau compteur la plus grande
//! valeur qu'un compteur ait jamais eue (TPM 2.0, partie 3, `TPM2_NV_Increment`).
//!
//! Commandes TPM 2.0 construites ici (octets gros-boutistes, sans dépendance), envoyées par un
//! `TransportTpm` : TBS (TPM Base Services) sous Windows (`protection_windows.rs`), faux TPM en
//! mémoire dans les tests. Autorisation par mot de passe vide (`TPM_RS_PW`) : hiérarchie
//! propriétaire (Windows ne lui donne pas de mot de passe depuis Windows 10 1607) pour créer
//! l'index, valeur d'autorisation vide de l'index pour l'augmenter et le lire.
//! Augmenter le compteur ne fait qu'ajouter des échecs : un autre programme qui le fait ne gagne
//! rien. Aucune donnée personnelle ne passe par le TPM.
//!
//! Création de l'index (décision utilisateur du 16/12/2026) : Windows refuse
//! `TPM2_NV_DefineSpace` à un programme non élevé (liste de blocage de TBS). L'application ne
//! le crée donc jamais elle-même : `definir` n'est appelé que par l'assistant élevé
//! (`assistant_compteur.rs`, lancé après confirmation de Windows, invite UAC). L'application
//! relit ensuite les attributs (`etat`) et refuse un index qui n'est pas exactement le nôtre.
//! L'index n'est jamais supprimé : la réinitialisation « EFFACER » le garde (il ne recule
//! jamais) et une nouvelle configuration du code repart de sa valeur actuelle.
//!
//! Toute réponse est lue avec contrôle des longueurs : jamais de panique sur une réponse
//! inattendue, seulement une erreur (sans donnée).

use crate::protection_cle::ErreurProtection;

/// Index NV du compteur (plage du propriétaire 0x01000000–0x013FFFFF).
pub const INDEX_NV: u32 = 0x0130_4352;

/// Envoi d'une commande TPM 2.0 brute, réponse brute.
pub trait TransportTpm {
    fn envoyer(&self, commande: &[u8]) -> Result<Vec<u8>, ErreurProtection>;
}

const ST_NO_SESSIONS: u16 = 0x8001;
const ST_SESSIONS: u16 = 0x8002;
pub(crate) const CC_NV_DEFINE: u32 = 0x0000_012A;
pub(crate) const CC_NV_INCREMENT: u32 = 0x0000_0134;
pub(crate) const CC_NV_READ: u32 = 0x0000_014E;
pub(crate) const CC_NV_READ_PUBLIC: u32 = 0x0000_0169;
const RH_OWNER: u32 = 0x4000_0001;
const RS_PW: u32 = 0x4000_0009;
const ALG_SHA256: u16 = 0x000B;

/// TPMA_NV : AUTHWRITE (bit 2) | type compteur (TPM_NT_COUNTER = 1, bits 4-7) | AUTHREAD
/// (bit 18) | NO_DA (bit 25 : jamais de verrouillage anti-martèlement du TPM à cause de lui).
pub(crate) const ATTRIBUTS: u32 = (1 << 2) | (1 << 4) | (1 << 18) | (1 << 25);
#[cfg(test)]
const NT_COUNTER: u32 = 1;
/// TPMA_NV_WRITTEN (bit 29) : posé par le TPM à la première augmentation, seul bit accepté en
/// plus de `ATTRIBUTS`.
pub(crate) const ATTRIBUT_WRITTEN: u32 = 1 << 29;
/// Taille des données d'un compteur NV (u64).
const TAILLE_COMPTEUR: u16 = 8;

pub(crate) const RC_SUCCESS: u32 = 0;
/// TPM_RC_NV_UNINITIALIZED : compteur créé mais jamais augmenté.
pub(crate) const RC_NV_UNINITIALIZED: u32 = 0x14A;
/// TPM_RC_NV_DEFINED : l'index existe déjà.
pub(crate) const RC_NV_DEFINED: u32 = 0x14C;
/// Avertissements passagers : TPM_RC_YIELDED, TPM_RC_TESTING, TPM_RC_NV_RATE, TPM_RC_RETRY.
const RC_PASSAGERS: [u32; 4] = [0x908, 0x90A, RC_NV_RATE, 0x922];
/// TPM_RC_NV_RATE : le TPM ralentit les écritures NV (protection de sa mémoire) ; il faut
/// attendre plus longtemps que pour les autres avertissements.
pub(crate) const RC_NV_RATE: u32 = 0x920;
const ESSAIS: usize = 6;

/// Attente avant un nouvel essai : 100 ms, ou 1 s pour TPM_RC_NV_RATE (au plus ~5 s en tout).
fn attente_avant_essai(rc: u32) -> std::time::Duration {
    std::time::Duration::from_millis(if rc == RC_NV_RATE { 1000 } else { 100 })
}

fn erreur(m: &str) -> ErreurProtection {
    ErreurProtection(m.into())
}

/// Zone d'autorisation : une session mot de passe vide.
fn session_mot_de_passe_vide(out: &mut Vec<u8>) {
    out.extend_from_slice(&9u32.to_be_bytes()); // authorizationSize
    out.extend_from_slice(&RS_PW.to_be_bytes());
    out.extend_from_slice(&0u16.to_be_bytes()); // nonce
    out.push(0); // sessionAttributes
    out.extend_from_slice(&0u16.to_be_bytes()); // hmac (mot de passe vide)
}

/// En-tête + corps ; la taille totale est écrite à la fin.
fn commande(tag: u16, cc: u32, corps: impl FnOnce(&mut Vec<u8>)) -> Vec<u8> {
    let mut out = tag.to_be_bytes().to_vec();
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&cc.to_be_bytes());
    corps(&mut out);
    let n = out.len() as u32;
    out[2..6].copy_from_slice(&n.to_be_bytes());
    out
}

pub(crate) fn cmd_lire_public(index: u32) -> Vec<u8> {
    commande(ST_NO_SESSIONS, CC_NV_READ_PUBLIC, |o| o.extend_from_slice(&index.to_be_bytes()))
}

pub(crate) fn cmd_definir(index: u32) -> Vec<u8> {
    commande(ST_SESSIONS, CC_NV_DEFINE, |o| {
        o.extend_from_slice(&RH_OWNER.to_be_bytes());
        session_mot_de_passe_vide(o);
        o.extend_from_slice(&0u16.to_be_bytes()); // auth de l'index : vide
        // TPM2B_NV_PUBLIC : nvIndex, nameAlg, attributs, authPolicy vide, dataSize 8.
        o.extend_from_slice(&14u16.to_be_bytes());
        o.extend_from_slice(&index.to_be_bytes());
        o.extend_from_slice(&ALG_SHA256.to_be_bytes());
        o.extend_from_slice(&ATTRIBUTS.to_be_bytes());
        o.extend_from_slice(&0u16.to_be_bytes());
        o.extend_from_slice(&8u16.to_be_bytes());
    })
}

pub(crate) fn cmd_augmenter(index: u32) -> Vec<u8> {
    commande(ST_SESSIONS, CC_NV_INCREMENT, |o| {
        o.extend_from_slice(&index.to_be_bytes()); // authHandle : l'index lui-même
        o.extend_from_slice(&index.to_be_bytes());
        session_mot_de_passe_vide(o);
    })
}

pub(crate) fn cmd_lire(index: u32) -> Vec<u8> {
    commande(ST_SESSIONS, CC_NV_READ, |o| {
        o.extend_from_slice(&index.to_be_bytes());
        o.extend_from_slice(&index.to_be_bytes());
        session_mot_de_passe_vide(o);
        o.extend_from_slice(&8u16.to_be_bytes()); // size
        o.extend_from_slice(&0u16.to_be_bytes()); // offset
    })
}

fn u16_a(r: &[u8], i: usize) -> Option<u16> {
    r.get(i..i + 2).map(|b| u16::from_be_bytes([b[0], b[1]]))
}

fn u32_a(r: &[u8], i: usize) -> Option<u32> {
    r.get(i..i + 4).map(|b| u32::from_be_bytes([b[0], b[1], b[2], b[3]]))
}

/// Code de retour d'une réponse dont l'en-tête est cohérent (taille annoncée = taille reçue).
pub(crate) fn code_retour(r: &[u8]) -> Result<u32, ErreurProtection> {
    let taille = u32_a(r, 2).ok_or_else(|| erreur("réponse du TPM illisible"))?;
    if taille as usize != r.len() {
        return Err(erreur("réponse du TPM illisible"));
    }
    u32_a(r, 6).ok_or_else(|| erreur("réponse du TPM illisible"))
}

/// Index absent : TPM_RC_HANDLE (format 1, erreur de handle), quel que soit le numéro de handle
/// (bits 8-10).
pub(crate) fn index_absent(rc: u32) -> bool {
    rc & 0x8FF == 0x08B
}

fn erreur_tpm(quoi: &str, rc: u32) -> ErreurProtection {
    ErreurProtection(format!("{quoi} (code TPM 0x{rc:03X})"))
}

/// TPM_E_COMMAND_BLOCKED : TBS refuse la commande à ce compte (liste de blocage de Windows ;
/// TPM2_NV_DefineSpace l'est pour un compte non élevé, constaté sur le Dell le 15/12/2026).
const RC_TBS_COMMANDE_BLOQUEE: u32 = 0x8028_0400;

/// Vrai si l'erreur vient de la liste de blocage de TBS (création du compteur impossible sans
/// droits d'administrateur), et non d'une panne du TPM.
pub(crate) fn bloque_par_windows(e: &ErreurProtection) -> bool {
    e.0.ends_with(&format!("(code TPM 0x{RC_TBS_COMMANDE_BLOQUEE:03X})"))
}

/// Zone publique d'un index NV (TPMS_NV_PUBLIC), telle que le TPM la rend.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct PublicNv {
    pub nom_alg: u16,
    pub attributs: u32,
    /// Taille de `authPolicy` (0 : aucune politique).
    pub taille_politique: u16,
    pub taille_donnees: u16,
}

impl PublicNv {
    /// Vrai si l'index est exactement celui que l'assistant crée : compteur de la hiérarchie
    /// propriétaire (aucun bit PLATFORMCREATE), mêmes attributs (seul WRITTEN peut s'ajouter),
    /// SHA-256, aucune politique, 8 octets. Tout autre index est refusé, jamais réutilisé.
    pub(crate) fn est_le_notre(&self) -> bool {
        self.nom_alg == ALG_SHA256
            && self.attributs & !ATTRIBUT_WRITTEN == ATTRIBUTS
            && self.taille_politique == 0
            && self.taille_donnees == TAILLE_COMPTEUR
    }
}

/// Zone publique de l'index, `None` s'il n'existe pas. L'index rendu doit être le nôtre.
pub(crate) fn lire_reponse_public(r: &[u8], index: u32) -> Result<Option<PublicNv>, ErreurProtection> {
    let rc = code_retour(r)?;
    if index_absent(rc) {
        return Ok(None);
    }
    if rc != RC_SUCCESS {
        return Err(erreur_tpm("lecture de l'index du compteur", rc));
    }
    let illisible = || erreur("réponse du TPM illisible");
    // TPM2B_NV_PUBLIC : taille (u16), nvIndex (u32), nameAlg (u16), attributs (u32),
    // authPolicy (TPM2B : u16 + octets), dataSize (u16).
    let taille = u16_a(r, 10).ok_or_else(illisible)? as usize;
    if taille < 14 || u32_a(r, 12) != Some(index) || r.len() < 12 + taille {
        return Err(illisible());
    }
    let nom_alg = u16_a(r, 16).ok_or_else(illisible)?;
    let attributs = u32_a(r, 18).ok_or_else(illisible)?;
    let taille_politique = u16_a(r, 22).ok_or_else(illisible)?;
    let fin_politique = 24 + taille_politique as usize;
    if fin_politique + 2 != 12 + taille {
        return Err(illisible());
    }
    let taille_donnees = u16_a(r, fin_politique).ok_or_else(illisible)?;
    Ok(Some(PublicNv { nom_alg, attributs, taille_politique, taille_donnees }))
}

/// Valeur du compteur, `None` s'il n'a jamais été augmenté.
pub(crate) fn lire_reponse_valeur(r: &[u8]) -> Result<Option<u64>, ErreurProtection> {
    let rc = code_retour(r)?;
    if rc == RC_NV_UNINITIALIZED {
        return Ok(None);
    }
    if rc != RC_SUCCESS {
        return Err(erreur_tpm("lecture du compteur", rc));
    }
    // parameterSize (u32) puis TPM2B_MAX_NV_BUFFER : taille (u16) = 8, valeur (u64).
    if u16_a(r, 14) != Some(8) {
        return Err(erreur("réponse du TPM illisible"));
    }
    let mut v = [0u8; 8];
    v.copy_from_slice(r.get(16..24).ok_or_else(|| erreur("réponse du TPM illisible"))?);
    Ok(Some(u64::from_be_bytes(v)))
}

/// Envoie la commande ; les avertissements passagers du TPM sont réessayés quelques fois.
fn envoyer(t: &dyn TransportTpm, cmd: &[u8]) -> Result<Vec<u8>, ErreurProtection> {
    let mut r = t.envoyer(cmd)?;
    for _ in 1..ESSAIS {
        match code_retour(&r) {
            Ok(rc) if RC_PASSAGERS.contains(&rc) => {
                std::thread::sleep(attente_avant_essai(rc));
                r = t.envoyer(cmd)?;
            }
            _ => break,
        }
    }
    Ok(r)
}

/// État de l'index du compteur dans le TPM.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EtatIndex {
    /// Aucun index à cette adresse : à créer par l'assistant élevé (invite UAC).
    Absent,
    /// Index exactement conforme (`PublicNv::est_le_notre`) : utilisable.
    Conforme,
    /// Un autre index occupe l'adresse : jamais utilisé (un index ordinaire pourrait être
    /// réécrit plus bas, une politique ou un autre propriétaire pourrait le contrôler).
    NonConforme,
}

/// Erreur rendue quand l'index n'existe pas (création par l'assistant élevé nécessaire).
pub(crate) const ERREUR_INDEX_ABSENT: &str = "compteur du TPM absent";
/// Erreur rendue quand l'index n'est pas exactement le nôtre.
pub(crate) const ERREUR_INDEX_NON_CONFORME: &str = "l'index du compteur n'a pas les attributs attendus";

/// Lit et vérifie la zone publique de l'index.
pub fn etat(t: &dyn TransportTpm, index: u32) -> Result<EtatIndex, ErreurProtection> {
    Ok(match lire_reponse_public(&envoyer(t, &cmd_lire_public(index))?, index)? {
        None => EtatIndex::Absent,
        Some(p) if p.est_le_notre() => EtatIndex::Conforme,
        Some(_) => EtatIndex::NonConforme,
    })
}

/// Vrai si l'index existe et est conforme ; erreur s'il ne l'est pas.
fn verifier_index(t: &dyn TransportTpm, index: u32) -> Result<bool, ErreurProtection> {
    match etat(t, index)? {
        EtatIndex::Absent => Ok(false),
        EtatIndex::Conforme => Ok(true),
        EtatIndex::NonConforme => Err(erreur(ERREUR_INDEX_NON_CONFORME)),
    }
}

/// Valeur actuelle, `None` si le compteur n'existe pas encore ou n'a jamais été augmenté.
pub fn lire(t: &dyn TransportTpm, index: u32) -> Result<Option<u64>, ErreurProtection> {
    if !verifier_index(t, index)? {
        return Ok(None);
    }
    lire_reponse_valeur(&envoyer(t, &cmd_lire(index))?)
}

/// Résultat de la création de l'index par l'assistant élevé.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Definition {
    Cree,
    /// Un index existait déjà à cette adresse (conforme ou non : l'application le vérifie).
    DejaDefini,
}

/// Crée l'index du compteur avec nos attributs exacts (assistant élevé seulement : Windows le
/// refuse à un programme non élevé, `bloque_par_windows`).
pub fn definir(t: &dyn TransportTpm, index: u32) -> Result<Definition, ErreurProtection> {
    match code_retour(&envoyer(t, &cmd_definir(index))?)? {
        RC_SUCCESS => Ok(Definition::Cree),
        RC_NV_DEFINED => Ok(Definition::DejaDefini),
        rc => Err(erreur_tpm("création du compteur", rc)),
    }
}

/// Augmente de 1 le compteur existant et rend la nouvelle valeur. Ne crée jamais l'index
/// (absent : `ERREUR_INDEX_ABSENT`).
pub fn augmenter(t: &dyn TransportTpm, index: u32) -> Result<u64, ErreurProtection> {
    if !verifier_index(t, index)? {
        return Err(erreur(ERREUR_INDEX_ABSENT));
    }
    let rc = code_retour(&envoyer(t, &cmd_augmenter(index))?)?;
    if rc != RC_SUCCESS {
        return Err(erreur_tpm("augmentation du compteur", rc));
    }
    lire_reponse_valeur(&envoyer(t, &cmd_lire(index))?)?
        .ok_or_else(|| erreur("compteur du TPM illisible après augmentation"))
}

// ── Faux TPM (tests) ─────────────────────────────────────────────────────────

#[cfg(test)]
pub(crate) mod faux {
    use super::*;
    use parking_lot::Mutex;
    use std::collections::HashMap;

    /// Index NV simulés : `(attributs, valeur)` ; un nouveau compteur part de la plus grande
    /// valeur connue (comme un vrai TPM).
    pub(crate) struct FauxTpm {
        pub index: Mutex<HashMap<u32, (u32, Option<u64>)>>,
        pub max: Mutex<u64>,
        /// Code rendu à la place de la réponse normale, une fois, pour une commande.
        pub forcer: Mutex<Vec<(u32, u32)>>,
        /// Zone publique rendue par NV_ReadPublic : algorithme du nom, politique, taille.
        pub public: Mutex<(u16, &'static [u8], u16)>,
    }

    impl Default for FauxTpm {
        fn default() -> Self {
            Self {
                index: Default::default(),
                max: Default::default(),
                forcer: Default::default(),
                public: Mutex::new((ALG_SHA256, &[], TAILLE_COMPTEUR)),
            }
        }
    }

    impl FauxTpm {
        /// TPM dont l'index a déjà été créé par l'assistant (jamais augmenté).
        pub(crate) fn avec_index() -> Self {
            let t = Self::default();
            t.index.lock().insert(INDEX_NV, (ATTRIBUTS, None));
            t
        }
    }

    fn reponse(tag: u16, rc: u32, corps: &[u8]) -> Vec<u8> {
        let mut r = tag.to_be_bytes().to_vec();
        r.extend_from_slice(&((10 + corps.len()) as u32).to_be_bytes());
        r.extend_from_slice(&rc.to_be_bytes());
        r.extend_from_slice(corps);
        r
    }

    impl TransportTpm for FauxTpm {
        fn envoyer(&self, c: &[u8]) -> Result<Vec<u8>, ErreurProtection> {
            let cc = u32_a(c, 6).unwrap();
            {
                let mut f = self.forcer.lock();
                if let Some(pos) = f.iter().position(|(k, _)| *k == cc) {
                    let (_, rc) = f.remove(pos);
                    return Ok(reponse(ST_NO_SESSIONS, rc, &[]));
                }
            }
            let mut idx = self.index.lock();
            Ok(match cc {
                CC_NV_READ_PUBLIC => {
                    let i = u32_a(c, 10).unwrap();
                    match idx.get(&i) {
                        None => reponse(ST_NO_SESSIONS, 0x18B, &[]),
                        Some((a, v)) => {
                            let (nom_alg, politique, taille) = *self.public.lock();
                            // Le TPM pose WRITTEN à la première augmentation.
                            let a = if v.is_some() { a | ATTRIBUT_WRITTEN } else { *a };
                            let mut b = ((14 + politique.len()) as u16).to_be_bytes().to_vec();
                            b.extend_from_slice(&i.to_be_bytes());
                            b.extend_from_slice(&nom_alg.to_be_bytes());
                            b.extend_from_slice(&a.to_be_bytes());
                            b.extend_from_slice(&(politique.len() as u16).to_be_bytes());
                            b.extend_from_slice(politique);
                            b.extend_from_slice(&taille.to_be_bytes());
                            b.extend_from_slice(&[0, 0]); // nom vide
                            reponse(ST_NO_SESSIONS, 0, &b)
                        }
                    }
                }
                CC_NV_DEFINE => {
                    let i = u32_a(c, 31).unwrap();
                    let a = u32_a(c, 37).unwrap();
                    match idx.entry(i) {
                        std::collections::hash_map::Entry::Occupied(_) => reponse(ST_SESSIONS, RC_NV_DEFINED, &[]),
                        std::collections::hash_map::Entry::Vacant(e) => {
                            e.insert((a, None));
                            reponse(ST_SESSIONS, 0, &[0, 0, 0, 0])
                        }
                    }
                }
                CC_NV_INCREMENT => {
                    let i = u32_a(c, 14).unwrap();
                    let mut max = self.max.lock();
                    match idx.get_mut(&i) {
                        None => reponse(ST_SESSIONS, 0x28B, &[]),
                        Some((_, v)) => {
                            let n = v.unwrap_or(*max) + 1;
                            *v = Some(n);
                            *max = (*max).max(n);
                            reponse(ST_SESSIONS, 0, &[0, 0, 0, 0])
                        }
                    }
                }
                CC_NV_READ => {
                    let i = u32_a(c, 14).unwrap();
                    match idx.get(&i) {
                        None => reponse(ST_SESSIONS, 0x28B, &[]),
                        Some((_, None)) => reponse(ST_SESSIONS, RC_NV_UNINITIALIZED, &[]),
                        Some((_, Some(v))) => {
                            let mut b = 10u32.to_be_bytes().to_vec();
                            b.extend_from_slice(&8u16.to_be_bytes());
                            b.extend_from_slice(&v.to_be_bytes());
                            reponse(ST_SESSIONS, 0, &b)
                        }
                    }
                }
                _ => reponse(ST_NO_SESSIONS, 0x143, &[]),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::faux::FauxTpm;
    use super::*;

    #[test]
    fn commande_lire_public_octets_exacts() {
        assert_eq!(
            cmd_lire_public(INDEX_NV),
            vec![0x80, 0x01, 0, 0, 0, 0x0E, 0, 0, 0x01, 0x69, 0x01, 0x30, 0x43, 0x52]
        );
    }

    #[test]
    fn commandes_taille_annoncee_egale_taille_reelle() {
        for c in [cmd_lire_public(INDEX_NV), cmd_definir(INDEX_NV), cmd_augmenter(INDEX_NV), cmd_lire(INDEX_NV)] {
            assert_eq!(u32_a(&c, 2).unwrap() as usize, c.len());
        }
        assert_eq!(cmd_augmenter(INDEX_NV).len(), 31);
        assert_eq!(cmd_lire(INDEX_NV).len(), 35);
        assert_eq!(cmd_definir(INDEX_NV).len(), 45);
    }

    #[test]
    fn commande_definir_attributs_compteur_sans_verrouillage_tpm() {
        let c = cmd_definir(INDEX_NV);
        assert_eq!(u32_a(&c, 10), Some(RH_OWNER));
        assert_eq!(u32_a(&c, 31), Some(INDEX_NV));
        assert_eq!(u32_a(&c, 37), Some(ATTRIBUTS));
        assert_eq!((ATTRIBUTS >> 4) & 0xF, NT_COUNTER);
        assert_ne!(ATTRIBUTS & (1 << 25), 0, "NO_DA");
    }

    #[test]
    fn code_retour_reponse_tronquee_ou_taille_fausse_erreur() {
        assert!(code_retour(&[]).is_err());
        assert!(code_retour(&[0x80, 0x01, 0, 0, 0, 0x0A, 0, 0]).is_err());
        assert!(code_retour(&[0x80, 0x01, 0, 0, 0, 0x0B, 0, 0, 0, 0]).is_err());
        assert_eq!(code_retour(&[0x80, 0x01, 0, 0, 0, 0x0A, 0, 0, 0, 0]), Ok(0));
    }

    #[test]
    fn index_absent_handle_un_ou_deux_mais_pas_autre_erreur() {
        assert!(index_absent(0x18B));
        assert!(index_absent(0x28B));
        assert!(!index_absent(0x9A2));
        assert!(!index_absent(0x14A));
        assert!(!index_absent(0x0CB), "erreur de paramètre, pas de handle");
    }

    #[test]
    fn lire_reponse_public_index_absent_reponse_reelle() {
        // Réponse d'un vrai TPM (TPM2_NV_ReadPublic sur un index libre) : 0x18B.
        let r = [0x80, 0x01, 0, 0, 0, 0x0A, 0, 0, 0x01, 0x8B];
        assert_eq!(lire_reponse_public(&r, INDEX_NV), Ok(None));
    }

    #[test]
    fn lire_reponse_public_autre_index_ou_tronquee_erreur() {
        let t = FauxTpm::default();
        t.index.lock().insert(0x0130_0000, (ATTRIBUTS, None));
        let r = t.envoyer(&cmd_lire_public(0x0130_0000)).unwrap();
        assert!(lire_reponse_public(&r, INDEX_NV).is_err());
        for n in 10..r.len() {
            let mut tronquee = r[..n].to_vec();
            tronquee[2..6].copy_from_slice(&(n as u32).to_be_bytes());
            if n < 26 {
                assert!(lire_reponse_public(&tronquee, 0x0130_0000).is_err());
            }
        }
    }

    #[test]
    fn lire_reponse_valeur_tronquee_jamais_de_panique() {
        let mut r = vec![0x80, 0x02, 0, 0, 0, 0, 0, 0, 0, 0];
        r.extend_from_slice(&10u32.to_be_bytes());
        r.extend_from_slice(&8u16.to_be_bytes());
        r.extend_from_slice(&7u64.to_be_bytes());
        let n = r.len() as u32;
        r[2..6].copy_from_slice(&n.to_be_bytes());
        assert_eq!(lire_reponse_valeur(&r), Ok(Some(7)));
        for n in 0..r.len() {
            let mut t = r[..n].to_vec();
            if n >= 6 {
                t[2..6].copy_from_slice(&(n as u32).to_be_bytes());
            }
            assert!(lire_reponse_valeur(&t).is_err());
        }
    }

    #[test]
    fn lire_reponse_valeur_taille_autre_que_huit_refusee() {
        let mut r = vec![0x80, 0x02, 0, 0, 0, 0, 0, 0, 0, 0];
        r.extend_from_slice(&6u32.to_be_bytes());
        r.extend_from_slice(&4u16.to_be_bytes());
        r.extend_from_slice(&[0, 0, 0, 7]);
        let n = r.len() as u32;
        r[2..6].copy_from_slice(&n.to_be_bytes());
        assert!(lire_reponse_valeur(&r).is_err());
    }

    #[test]
    fn augmenter_index_cree_par_l_assistant_augmente_de_un() {
        let t = FauxTpm::avec_index();
        *t.max.lock() = 41;
        assert_eq!(lire(&t, INDEX_NV), Ok(None));
        assert_eq!(augmenter(&t, INDEX_NV), Ok(42));
        assert_eq!(augmenter(&t, INDEX_NV), Ok(43));
        assert_eq!(lire(&t, INDEX_NV), Ok(Some(43)));
    }

    #[test]
    fn augmenter_index_absent_ne_le_cree_jamais() {
        let t = FauxTpm::default();
        assert_eq!(augmenter(&t, INDEX_NV), Err(erreur(ERREUR_INDEX_ABSENT)));
        assert!(t.index.lock().is_empty(), "aucun NV_DefineSpace hors de l'assistant");
    }

    #[test]
    fn lire_compteur_cree_jamais_augmente_none() {
        let t = FauxTpm::avec_index();
        assert_eq!(lire(&t, INDEX_NV), Ok(None));
    }

    #[test]
    fn definir_cree_l_index_avec_nos_attributs_exacts() {
        let t = FauxTpm::default();
        assert_eq!(definir(&t, INDEX_NV), Ok(Definition::Cree));
        assert_eq!(t.index.lock()[&INDEX_NV].0, ATTRIBUTS);
        assert_eq!(etat(&t, INDEX_NV), Ok(EtatIndex::Conforme));
    }

    #[test]
    fn definir_index_existant_deja_defini_sans_le_modifier() {
        let t = FauxTpm::default();
        t.index.lock().insert(INDEX_NV, (ATTRIBUTS & !(1 << 25), Some(7)));
        assert_eq!(definir(&t, INDEX_NV), Ok(Definition::DejaDefini));
        assert_eq!(t.index.lock()[&INDEX_NV], (ATTRIBUTS & !(1 << 25), Some(7)));
    }

    #[test]
    fn definir_refuse_par_le_tpm_erreur_avec_code_sans_donnee() {
        let t = FauxTpm::default();
        t.forcer.lock().push((CC_NV_DEFINE, 0x9A2)); // TPM_RC_BAD_AUTH (propriétaire protégé)
        let e = definir(&t, INDEX_NV).unwrap_err();
        assert!(e.0.contains("0x9A2"));
    }

    #[test]
    fn etat_index_absent() {
        assert_eq!(etat(&FauxTpm::default(), INDEX_NV), Ok(EtatIndex::Absent));
    }

    #[test]
    fn etat_index_augmente_bit_written_accepte() {
        let t = FauxTpm::avec_index();
        augmenter(&t, INDEX_NV).unwrap();
        assert_eq!(etat(&t, INDEX_NV), Ok(EtatIndex::Conforme));
    }

    #[test]
    fn etat_index_ordinaire_non_conforme_et_jamais_utilise() {
        let t = FauxTpm::default();
        // Index « ordinaire » (TPM_NT_ORDINARY) : sa valeur pourrait être réécrite plus bas.
        t.index.lock().insert(INDEX_NV, (ATTRIBUTS & !(0xF << 4), Some(0)));
        assert_eq!(etat(&t, INDEX_NV), Ok(EtatIndex::NonConforme));
        assert_eq!(lire(&t, INDEX_NV), Err(erreur(ERREUR_INDEX_NON_CONFORME)));
        assert_eq!(augmenter(&t, INDEX_NV), Err(erreur(ERREUR_INDEX_NON_CONFORME)));
    }

    #[test]
    fn etat_attribut_en_plus_ou_en_moins_non_conforme() {
        for a in [
            ATTRIBUTS | (1 << 30),  // PLATFORMCREATE : index de la plate-forme
            ATTRIBUTS | (1 << 1),   // OWNERWRITE
            ATTRIBUTS | (1 << 3),   // POLICYWRITE
            ATTRIBUTS | (1 << 11),  // WRITELOCKED
            ATTRIBUTS | (1 << 10),  // POLICY_DELETE
            ATTRIBUTS & !(1 << 25), // sans NO_DA
            ATTRIBUTS & !(1 << 2),  // sans AUTHWRITE
        ] {
            let t = FauxTpm::default();
            t.index.lock().insert(INDEX_NV, (a, None));
            assert_eq!(etat(&t, INDEX_NV), Ok(EtatIndex::NonConforme), "attributs {a:#X}");
        }
    }

    #[test]
    fn etat_politique_nom_ou_taille_differents_non_conforme() {
        for public in [
            (0x0004u16, &[][..], 8u16),      // SHA-1
            (ALG_SHA256, &[1u8; 32][..], 8), // politique d'autorisation
            (ALG_SHA256, &[][..], 4),        // taille autre que 8
        ] {
            let t = FauxTpm::avec_index();
            *t.public.lock() = public;
            assert_eq!(etat(&t, INDEX_NV), Ok(EtatIndex::NonConforme), "{public:?}");
        }
    }

    #[test]
    fn lire_reponse_public_taille_incoherente_erreur() {
        let t = FauxTpm::avec_index();
        let mut r = t.envoyer(&cmd_lire_public(INDEX_NV)).unwrap();
        // Taille de la politique annoncée plus grande que la zone publique.
        r[23] = 4;
        assert!(lire_reponse_public(&r, INDEX_NV).is_err());
    }

    #[test]
    fn augmentation_refusee_erreur() {
        let t = FauxTpm::avec_index();
        augmenter(&t, INDEX_NV).unwrap();
        t.forcer.lock().push((CC_NV_INCREMENT, 0x98E)); // TPM_RC_AUTH_FAIL
        assert!(augmenter(&t, INDEX_NV).is_err());
    }

    #[test]
    fn avertissement_passager_reessaye() {
        let t = FauxTpm::avec_index();
        augmenter(&t, INDEX_NV).unwrap();
        t.forcer.lock().push((CC_NV_INCREMENT, 0x922)); // TPM_RC_RETRY
        assert_eq!(augmenter(&t, INDEX_NV), Ok(2));
    }

    #[test]
    fn attente_avant_essai_plus_longue_pour_nv_rate() {
        assert_eq!(attente_avant_essai(RC_NV_RATE), std::time::Duration::from_secs(1));
        assert_eq!(attente_avant_essai(0x922), std::time::Duration::from_millis(100));
    }

    #[test]
    fn creation_bloquee_par_windows_erreur_avec_code_tbs() {
        // Réponse réelle de TBS pour TPM2_NV_DefineSpace d'un compte standard (Dell, 15/12/2026) :
        // TPM_E_COMMAND_BLOCKED (0x80280400) dans le code de retour.
        let t = FauxTpm::default();
        t.forcer.lock().push((CC_NV_DEFINE, 0x8028_0400));
        let e = definir(&t, INDEX_NV).unwrap_err();
        assert!(bloque_par_windows(&e), "{}", e.0);
    }

    #[test]
    fn bloque_par_windows_autre_erreur_du_tpm_faux() {
        let t = FauxTpm::default();
        t.forcer.lock().push((CC_NV_DEFINE, 0x9A2));
        let e = definir(&t, INDEX_NV).unwrap_err();
        assert!(!bloque_par_windows(&e), "{}", e.0);
    }
}
