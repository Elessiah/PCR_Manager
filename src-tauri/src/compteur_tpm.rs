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
//! propriétaire (Windows ne lui donne pas de mot de passe depuis Windows 10 1607) pour créer et
//! supprimer l'index, valeur d'autorisation vide de l'index pour l'augmenter et le lire.
//! Augmenter le compteur ne fait qu'ajouter des échecs : un autre programme qui le fait ne gagne
//! rien. Aucune donnée personnelle ne passe par le TPM.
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
pub(crate) const CC_NV_UNDEFINE: u32 = 0x0000_0122;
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
const NT_COUNTER: u32 = 1;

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

pub(crate) fn cmd_supprimer(index: u32) -> Vec<u8> {
    commande(ST_SESSIONS, CC_NV_UNDEFINE, |o| {
        o.extend_from_slice(&RH_OWNER.to_be_bytes());
        o.extend_from_slice(&index.to_be_bytes());
        session_mot_de_passe_vide(o);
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

/// Attributs de l'index, `None` s'il n'existe pas. L'index rendu doit être le nôtre.
pub(crate) fn lire_reponse_public(r: &[u8], index: u32) -> Result<Option<u32>, ErreurProtection> {
    let rc = code_retour(r)?;
    if index_absent(rc) {
        return Ok(None);
    }
    if rc != RC_SUCCESS {
        return Err(erreur_tpm("lecture de l'index du compteur", rc));
    }
    // TPM2B_NV_PUBLIC : taille (u16), nvIndex (u32), nameAlg (u16), attributs (u32), …
    let taille = u16_a(r, 10).ok_or_else(|| erreur("réponse du TPM illisible"))?;
    if taille < 10 || u32_a(r, 12) != Some(index) {
        return Err(erreur("réponse du TPM illisible"));
    }
    u32_a(r, 18).map(Some).ok_or_else(|| erreur("réponse du TPM illisible"))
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

/// Vrai si l'index existe ; refuse un index qui n'est pas un compteur (un index ordinaire placé
/// à cette adresse pourrait être réécrit à une valeur plus basse).
fn verifier_index(t: &dyn TransportTpm, index: u32) -> Result<bool, ErreurProtection> {
    match lire_reponse_public(&envoyer(t, &cmd_lire_public(index))?, index)? {
        None => Ok(false),
        Some(a) if (a >> 4) & 0xF == NT_COUNTER => Ok(true),
        Some(_) => Err(erreur("l'index du compteur n'est pas un compteur du TPM")),
    }
}

/// Valeur actuelle, `None` si le compteur n'existe pas encore ou n'a jamais été augmenté.
pub fn lire(t: &dyn TransportTpm, index: u32) -> Result<Option<u64>, ErreurProtection> {
    if !verifier_index(t, index)? {
        return Ok(None);
    }
    lire_reponse_valeur(&envoyer(t, &cmd_lire(index))?)
}

/// Crée le compteur s'il manque, l'augmente de 1 et rend la nouvelle valeur.
pub fn augmenter(t: &dyn TransportTpm, index: u32) -> Result<u64, ErreurProtection> {
    if !verifier_index(t, index)? {
        let rc = code_retour(&envoyer(t, &cmd_definir(index))?)?;
        if rc != RC_SUCCESS && rc != RC_NV_DEFINED {
            return Err(erreur_tpm("création du compteur", rc));
        }
        if !verifier_index(t, index)? {
            return Err(erreur("compteur du TPM introuvable après sa création"));
        }
    }
    let rc = code_retour(&envoyer(t, &cmd_augmenter(index))?)?;
    if rc != RC_SUCCESS {
        return Err(erreur_tpm("augmentation du compteur", rc));
    }
    lire_reponse_valeur(&envoyer(t, &cmd_lire(index))?)?
        .ok_or_else(|| erreur("compteur du TPM illisible après augmentation"))
}

/// Supprime l'index (réinitialisation « EFFACER » seulement). Absent : rien à faire.
pub fn supprimer(t: &dyn TransportTpm, index: u32) -> Result<(), ErreurProtection> {
    let rc = code_retour(&envoyer(t, &cmd_supprimer(index))?)?;
    if rc == RC_SUCCESS || index_absent(rc) {
        return Ok(());
    }
    Err(erreur_tpm("suppression du compteur", rc))
}

// ── Faux TPM (tests) ─────────────────────────────────────────────────────────

#[cfg(test)]
pub(crate) mod faux {
    use super::*;
    use parking_lot::Mutex;
    use std::collections::HashMap;

    /// Index NV simulés : `(attributs, valeur)` ; un nouveau compteur part de la plus grande
    /// valeur connue (comme un vrai TPM).
    #[derive(Default)]
    pub(crate) struct FauxTpm {
        pub index: Mutex<HashMap<u32, (u32, Option<u64>)>>,
        pub max: Mutex<u64>,
        /// Code rendu à la place de la réponse normale, une fois, pour une commande.
        pub forcer: Mutex<Vec<(u32, u32)>>,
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
                        Some((a, _)) => {
                            let mut b = 14u16.to_be_bytes().to_vec();
                            b.extend_from_slice(&i.to_be_bytes());
                            b.extend_from_slice(&ALG_SHA256.to_be_bytes());
                            b.extend_from_slice(&a.to_be_bytes());
                            b.extend_from_slice(&[0, 0, 0, 8]);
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
                CC_NV_UNDEFINE => {
                    let i = u32_a(c, 14).unwrap();
                    if idx.remove(&i).is_some() {
                        reponse(ST_SESSIONS, 0, &[0, 0, 0, 0])
                    } else {
                        reponse(ST_SESSIONS, 0x28B, &[])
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
        for c in [
            cmd_lire_public(INDEX_NV),
            cmd_definir(INDEX_NV),
            cmd_augmenter(INDEX_NV),
            cmd_lire(INDEX_NV),
            cmd_supprimer(INDEX_NV),
        ] {
            assert_eq!(u32_a(&c, 2).unwrap() as usize, c.len());
        }
        assert_eq!(cmd_augmenter(INDEX_NV).len(), 31);
        assert_eq!(cmd_lire(INDEX_NV).len(), 35);
        assert_eq!(cmd_supprimer(INDEX_NV).len(), 31);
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
            if n < 22 {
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
    fn augmenter_cree_le_compteur_puis_augmente_de_un() {
        let t = FauxTpm::default();
        *t.max.lock() = 41;
        assert_eq!(lire(&t, INDEX_NV), Ok(None));
        assert_eq!(augmenter(&t, INDEX_NV), Ok(42));
        assert_eq!(augmenter(&t, INDEX_NV), Ok(43));
        assert_eq!(lire(&t, INDEX_NV), Ok(Some(43)));
        assert_eq!(t.index.lock()[&INDEX_NV].0, ATTRIBUTS);
    }

    #[test]
    fn lire_compteur_cree_jamais_augmente_none() {
        let t = FauxTpm::default();
        t.index.lock().insert(INDEX_NV, (ATTRIBUTS, None));
        assert_eq!(lire(&t, INDEX_NV), Ok(None));
    }

    #[test]
    fn supprimer_puis_recreer_ne_recule_jamais() {
        let t = FauxTpm::default();
        for _ in 0..5 {
            augmenter(&t, INDEX_NV).unwrap();
        }
        supprimer(&t, INDEX_NV).unwrap();
        assert_eq!(lire(&t, INDEX_NV), Ok(None));
        assert_eq!(augmenter(&t, INDEX_NV), Ok(6));
    }

    #[test]
    fn supprimer_index_absent_sans_erreur() {
        assert_eq!(supprimer(&FauxTpm::default(), INDEX_NV), Ok(()));
    }

    #[test]
    fn supprimer_refuse_par_le_tpm_erreur() {
        let t = FauxTpm::default();
        t.forcer.lock().push((CC_NV_UNDEFINE, 0x9A2));
        assert!(supprimer(&t, INDEX_NV).is_err());
    }

    #[test]
    fn index_ordinaire_a_la_place_du_compteur_refuse() {
        let t = FauxTpm::default();
        // Index « ordinaire » (TPM_NT_ORDINARY) : sa valeur pourrait être réécrite plus bas.
        t.index.lock().insert(INDEX_NV, (ATTRIBUTS & !(0xF << 4), Some(0)));
        assert!(lire(&t, INDEX_NV).is_err());
        assert!(augmenter(&t, INDEX_NV).is_err());
    }

    #[test]
    fn creation_refusee_par_le_tpm_erreur_avec_code_sans_donnee() {
        let t = FauxTpm::default();
        t.forcer.lock().push((CC_NV_DEFINE, 0x9A2)); // TPM_RC_BAD_AUTH (propriétaire protégé)
        let e = augmenter(&t, INDEX_NV).unwrap_err();
        assert!(e.0.contains("0x9A2"));
    }

    #[test]
    fn augmentation_refusee_erreur() {
        let t = FauxTpm::default();
        augmenter(&t, INDEX_NV).unwrap();
        t.forcer.lock().push((CC_NV_INCREMENT, 0x98E)); // TPM_RC_AUTH_FAIL
        assert!(augmenter(&t, INDEX_NV).is_err());
    }

    #[test]
    fn avertissement_passager_reessaye() {
        let t = FauxTpm::default();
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
        let e = augmenter(&t, INDEX_NV).unwrap_err();
        assert!(bloque_par_windows(&e), "{}", e.0);
    }

    #[test]
    fn bloque_par_windows_autre_erreur_du_tpm_faux() {
        let t = FauxTpm::default();
        t.forcer.lock().push((CC_NV_DEFINE, 0x9A2));
        let e = augmenter(&t, INDEX_NV).unwrap_err();
        assert!(!bloque_par_windows(&e), "{}", e.0);
    }

    #[test]
    fn index_deja_cree_par_un_appel_concurrent_accepte() {
        let t = FauxTpm::default();
        t.forcer.lock().push((CC_NV_READ_PUBLIC, 0x18B));
        t.index.lock().insert(INDEX_NV, (ATTRIBUTS, None));
        assert_eq!(augmenter(&t, INDEX_NV), Ok(1));
    }
}
