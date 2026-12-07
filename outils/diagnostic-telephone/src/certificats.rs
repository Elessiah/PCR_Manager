//! Autorités locales et certificats serveur du diagnostic (lot P1).
//!
//! Trois autorités sont créées à chaque lancement, chacune signe UN certificat serveur puis sa
//! clé privée est abandonnée (option A de `docs/saisie-telephone.md` § 5.1) :
//!
//! | Port      | Autorité                         | Attendu si iOS applique *Name Constraints* |
//! |-----------|----------------------------------|--------------------------------------------|
//! | principal | sans contrainte (référence)      | connexion acceptée                         |
//! | +1        | contrainte compatible            | connexion acceptée                         |
//! | +2        | contrainte incompatible          | connexion **refusée**                      |
//!
//! Rien n'est écrit sur disque ici : les clés privées ne vivent qu'en mémoire du processus.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

use rcgen::{
    BasicConstraints, CertificateParams, CidrSubnet, DistinguishedName, DnType,
    ExtendedKeyUsagePurpose, GeneralSubtree, IsCa, Issuer, KeyPair, KeyUsagePurpose,
    NameConstraints, PKCS_ECDSA_P256_SHA256, SanType, SerialNumber,
};
use sha2::{Digest, Sha256};
use time::{Duration, OffsetDateTime};
use zeroize::Zeroizing;

/// Durée de validité maximale acceptée par iOS pour un certificat serveur (Apple 103769).
pub const VALIDITE_JOURS: i64 = 825;

/// Domaine et plage volontairement inatteignables pour l'autorité « incompatible ».
pub const DOMAINE_INCOMPATIBLE: &str = "pcr-manager.invalid";
const PLAGE_INCOMPATIBLE: ([u8; 4], u8) = ([192, 0, 2, 0], 24); // TEST-NET-1 (RFC 5737)

/// Contrainte de noms portée par une autorité.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Contrainte {
    /// Aucune extension *Name Constraints* (référence : option A sans contrainte).
    Aucune,
    /// Limitée à `<nom>.local` et aux plages privées : le certificat serveur doit être accepté.
    Compatible,
    /// Limitée à un domaine et une plage qui ne contiennent pas le Mac : le certificat serveur
    /// doit être refusé si iOS applique l'extension.
    Incompatible,
}

impl Contrainte {
    pub const TOUTES: [Contrainte; 3] = [
        Contrainte::Aucune,
        Contrainte::Compatible,
        Contrainte::Incompatible,
    ];

    /// Libellé affiché (nom de l'autorité dans *Réglages des certificats*).
    pub fn libelle(self) -> &'static str {
        match self {
            Contrainte::Aucune => "1 sans contrainte",
            Contrainte::Compatible => "2 contrainte compatible",
            Contrainte::Incompatible => "3 contrainte incompatible",
        }
    }
}

/// Une autorité et le certificat serveur qu'elle a signé. La clé de l'autorité n'existe plus.
pub struct JeuCertificats {
    pub contrainte: Contrainte,
    pub nom_autorite: String,
    pub autorite_der: Vec<u8>,
    pub serveur_der: Vec<u8>,
    /// Clé privée PKCS#8 du certificat serveur : effacée de la mémoire à la libération si elle
    /// est encore là ; le serveur la déplace vers rustls (voir `serveur::config_tls`).
    pub cle_serveur_pkcs8: Zeroizing<Vec<u8>>,
}

/// Vérifie et normalise le nom local du Mac (`scutil --get LocalHostName`) : lettres, chiffres
/// et tirets, 1 à 63 caractères, ni tiret initial ni final. Renvoie le nom en minuscules, sans
/// `.local` (les navigateurs écrivent l'hôte en minuscules, § 4.1).
pub fn normaliser_nom_local(nom: &str) -> Result<String, String> {
    let nom = nom.trim();
    let nom = nom.strip_suffix(".local").unwrap_or(nom);
    let valide = !nom.is_empty()
        && nom.len() <= 63
        && !nom.starts_with('-')
        && !nom.ends_with('-')
        && nom.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if !valide {
        return Err("Nom local du Mac invalide (lettres, chiffres et tirets seulement)".into());
    }
    Ok(nom.to_ascii_lowercase())
}

fn numero_de_serie() -> SerialNumber {
    let mut octets: [u8; 16] = rand::random();
    // Entier DER positif et de longueur fixe : premier octet entre 0x01 et 0x7F.
    octets[0] = (octets[0] & 0x7f) | 0x01;
    SerialNumber::from_slice(&octets)
}

fn sous_arbres(contrainte: Contrainte, hote: &str) -> Option<NameConstraints> {
    let ip = |a: [u8; 4], p: u8| GeneralSubtree::IpAddress(CidrSubnet::from_v4_prefix(a, p));
    let permis = match contrainte {
        Contrainte::Aucune => return None,
        Contrainte::Compatible => vec![
            GeneralSubtree::DnsName(hote.to_string()),
            ip([10, 0, 0, 0], 8),
            ip([172, 16, 0, 0], 12),
            ip([192, 168, 0, 0], 16),
            GeneralSubtree::IpAddress(CidrSubnet::from_addr_prefix(
                IpAddr::V6(Ipv6Addr::new(0xfe80, 0, 0, 0, 0, 0, 0, 0)),
                10,
            )),
        ],
        Contrainte::Incompatible => vec![
            GeneralSubtree::DnsName(DOMAINE_INCOMPATIBLE.to_string()),
            ip(PLAGE_INCOMPATIBLE.0, PLAGE_INCOMPATIBLE.1),
        ],
    };
    Some(NameConstraints {
        permitted_subtrees: permis,
        excluded_subtrees: Vec::new(),
    })
}

fn erreur(e: rcgen::Error) -> String {
    format!("Génération du certificat impossible : {e}")
}

/// Crée une autorité (ECDSA P-256, `CA:true`, longueur de chaîne 0, CN), lui fait signer un
/// certificat serveur pour `<nom>.local` et les adresses IPv4 données, puis abandonne la clé de
/// l'autorité. Validité : `VALIDITE_JOURS` à partir d'une heure avant `maintenant`.
pub fn generer(
    nom_local: &str,
    ipv4: &[Ipv4Addr],
    contrainte: Contrainte,
    maintenant: OffsetDateTime,
) -> Result<JeuCertificats, String> {
    let nom = normaliser_nom_local(nom_local)?;
    let hote = format!("{nom}.local");
    let debut = maintenant - Duration::hours(1);
    let fin = debut + Duration::days(VALIDITE_JOURS);
    let nom_autorite = format!("PCR Manager diagnostic {} — {hote}", contrainte.libelle());

    // ── Autorité ──
    let mut ca = CertificateParams::default();
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, nom_autorite.clone());
    dn.push(DnType::OrganizationName, "PCR Manager (diagnostic local)");
    ca.distinguished_name = dn;
    ca.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    ca.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    ca.name_constraints = sous_arbres(contrainte, &hote);
    ca.not_before = debut;
    ca.not_after = fin;
    ca.serial_number = Some(numero_de_serie());
    let cle_ca = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(erreur)?;
    let autorite = ca.self_signed(&cle_ca).map_err(erreur)?;

    // ── Certificat serveur ──
    let mut srv = CertificateParams::default();
    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, hote.clone());
    srv.distinguished_name = dn;
    srv.subject_alt_names =
        std::iter::once(SanType::DnsName(hote.clone().try_into().map_err(erreur)?))
            .chain(ipv4.iter().map(|ip| SanType::IpAddress(IpAddr::V4(*ip))))
            .collect();
    srv.is_ca = IsCa::ExplicitNoCa;
    srv.key_usages = vec![KeyUsagePurpose::DigitalSignature];
    srv.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
    srv.use_authority_key_identifier_extension = true;
    srv.not_before = debut;
    srv.not_after = fin;
    srv.serial_number = Some(numero_de_serie());
    let cle_srv = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256).map_err(erreur)?;
    let serveur = {
        let emetteur = Issuer::new(ca, cle_ca);
        let cert = srv.signed_by(&cle_srv, &emetteur).map_err(erreur)?;
        // `emetteur` (et la clé de l'autorité qu'il possède) est libéré ici : plus personne ne
        // peut signer pour cette autorité. Limite connue : rcgen et ring n'effacent pas leurs
        // tampons internes à la libération (voir docs/saisie-telephone-diagnostic.md).
        drop(emetteur);
        cert
    };

    Ok(JeuCertificats {
        contrainte,
        nom_autorite,
        autorite_der: autorite.der().to_vec(),
        serveur_der: serveur.der().to_vec(),
        cle_serveur_pkcs8: Zeroizing::new(cle_srv.serialize_der()),
    })
}

/// Empreinte SHA-256 d'un certificat DER, en hexadécimal majuscule par groupes de 4 caractères
/// (format de l'écran de comparaison, § 5.2).
pub fn empreinte_sha256(der: &[u8]) -> String {
    let hex: Vec<String> = Sha256::digest(der)
        .iter()
        .map(|o| format!("{o:02X}"))
        .collect();
    hex.chunks(2)
        .map(|g| g.concat())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use x509_parser::extensions::{GeneralName, ParsedExtension};
    use x509_parser::prelude::*;

    fn maintenant() -> OffsetDateTime {
        OffsetDateTime::now_utc()
    }

    fn jeu(c: Contrainte) -> JeuCertificats {
        generer(
            "Mac-Test",
            &[Ipv4Addr::new(192, 168, 1, 20)],
            c,
            maintenant(),
        )
        .unwrap()
    }

    #[test]
    fn nom_local_normalise_et_controle() {
        assert_eq!(normaliser_nom_local("Mac-De-Test").unwrap(), "mac-de-test");
        assert_eq!(normaliser_nom_local("poste1.local\n").unwrap(), "poste1");
        let long = "a".repeat(64);
        for mauvais in [
            "",
            "-mac",
            "mac-",
            "mac test",
            "mac_test",
            "mac.local.evil",
            "é",
            &long,
        ] {
            assert!(
                normaliser_nom_local(mauvais).is_err(),
                "{mauvais:?} doit être refusé"
            );
        }
    }

    #[test]
    fn autorite_porte_cn_basic_constraints_et_usages() {
        for c in Contrainte::TOUTES {
            let j = jeu(c);
            let (_, ca) = X509Certificate::from_der(&j.autorite_der).unwrap();
            let cn = ca
                .subject()
                .iter_common_name()
                .next()
                .unwrap()
                .as_str()
                .unwrap();
            assert!(cn.starts_with("PCR Manager diagnostic"), "{cn}");
            assert!(cn.contains("mac-test.local"));
            assert_eq!(ca.subject(), ca.issuer(), "autorité auto-signée");
            let bc = ca.basic_constraints().unwrap().unwrap().value;
            assert!(bc.ca);
            assert_eq!(bc.path_len_constraint, Some(0));
            let ku = ca.key_usage().unwrap().unwrap().value;
            assert!(ku.key_cert_sign());
            assert!(!ku.digital_signature());
            assert_eq!(
                ca.signature_algorithm.algorithm,
                x509_parser::oid_registry::OID_SIG_ECDSA_WITH_SHA256
            );
            assert!(ca.verify_signature(None).is_ok());
        }
    }

    #[test]
    fn certificat_serveur_san_eku_et_pas_ca() {
        let j = jeu(Contrainte::Aucune);
        let (_, srv) = X509Certificate::from_der(&j.serveur_der).unwrap();
        let san = srv.subject_alternative_name().unwrap().unwrap().value;
        let noms: Vec<String> = san
            .general_names
            .iter()
            .map(|n| match n {
                GeneralName::DNSName(d) => d.to_string(),
                GeneralName::IPAddress(ip) => format!("{ip:?}"),
                autre => panic!("nom inattendu {autre:?}"),
            })
            .collect();
        assert_eq!(
            noms,
            vec![
                "mac-test.local".to_string(),
                format!("{:?}", &[192u8, 168, 1, 20][..])
            ]
        );
        let cn = srv
            .subject()
            .iter_common_name()
            .next()
            .unwrap()
            .as_str()
            .unwrap();
        assert_eq!(cn, "mac-test.local");
        let eku = srv.extended_key_usage().unwrap().unwrap().value;
        assert!(eku.server_auth);
        let bc = srv.basic_constraints().unwrap().unwrap().value;
        assert!(!bc.ca);
        let (_, ca) = X509Certificate::from_der(&j.autorite_der).unwrap();
        assert_eq!(srv.issuer(), ca.subject());
        assert!(
            srv.verify_signature(Some(ca.public_key())).is_ok(),
            "signé par l'autorité"
        );
    }

    #[test]
    fn validite_au_plus_825_jours_et_deja_commencee() {
        let t = maintenant();
        for c in Contrainte::TOUTES {
            let j = generer("mac", &[], c, t).unwrap();
            for der in [&j.autorite_der, &j.serveur_der] {
                let (_, x) = X509Certificate::from_der(der).unwrap();
                let debut = x.validity().not_before.timestamp();
                let fin = x.validity().not_after.timestamp();
                assert!(fin - debut <= VALIDITE_JOURS * 86_400, "≤ 825 jours");
                assert!(debut <= t.unix_timestamp(), "valide dès maintenant");
                assert!(fin > t.unix_timestamp() + 800 * 86_400);
            }
        }
    }

    fn contraintes(der: &[u8]) -> Option<(Vec<String>, usize)> {
        let (_, ca) = X509Certificate::from_der(der).unwrap();
        let nc = ca
            .extensions()
            .iter()
            .find_map(|e| match e.parsed_extension() {
                ParsedExtension::NameConstraints(nc) => Some(nc.clone()),
                _ => None,
            })?;
        let permis = nc.permitted_subtrees.unwrap_or_default();
        let noms = permis
            .iter()
            .map(|s| match &s.base {
                GeneralName::DNSName(d) => format!("dns:{d}"),
                GeneralName::IPAddress(b) => format!("ip:{b:?}"),
                autre => format!("{autre:?}"),
            })
            .collect();
        Some((noms, nc.excluded_subtrees.map(|e| e.len()).unwrap_or(0)))
    }

    #[test]
    fn name_constraints_selon_l_autorite() {
        assert!(contraintes(&jeu(Contrainte::Aucune).autorite_der).is_none());

        let (permis, exclus) = contraintes(&jeu(Contrainte::Compatible).autorite_der).unwrap();
        assert_eq!(exclus, 0);
        assert!(
            permis.contains(&"dns:mac-test.local".to_string()),
            "{permis:?}"
        );
        assert!(permis.contains(&format!("ip:{:?}", &[192u8, 168, 0, 0, 255, 255, 0, 0][..])));
        assert!(permis.contains(&format!("ip:{:?}", &[172u8, 16, 0, 0, 255, 240, 0, 0][..])));
        assert!(permis.contains(&format!("ip:{:?}", &[10u8, 0, 0, 0, 255, 0, 0, 0][..])));

        let (permis, _) = contraintes(&jeu(Contrainte::Incompatible).autorite_der).unwrap();
        assert_eq!(
            permis,
            vec![
                format!("dns:{DOMAINE_INCOMPATIBLE}"),
                format!("ip:{:?}", &[192u8, 0, 2, 0, 255, 255, 255, 0][..]),
            ]
        );
    }

    #[test]
    fn chaque_lancement_cree_des_cles_et_numeros_differents() {
        let a = jeu(Contrainte::Aucune);
        let b = jeu(Contrainte::Aucune);
        assert_ne!(a.autorite_der, b.autorite_der);
        assert_ne!(*a.cle_serveur_pkcs8, *b.cle_serveur_pkcs8);
        let (_, x) = X509Certificate::from_der(&a.autorite_der).unwrap();
        let serie = x.raw_serial();
        assert!(serie.len() == 16 && serie[0] < 0x80 && serie[0] > 0);
    }

    #[test]
    fn seule_la_cle_du_certificat_serveur_est_gardee() {
        let j = jeu(Contrainte::Aucune);
        let cle = KeyPair::try_from(j.cle_serveur_pkcs8.as_slice()).unwrap();
        let (_, srv) = X509Certificate::from_der(&j.serveur_der).unwrap();
        let (_, ca) = X509Certificate::from_der(&j.autorite_der).unwrap();
        let publique = cle.public_key_raw();
        assert_eq!(srv.public_key().subject_public_key.data.as_ref(), publique);
        assert_ne!(ca.public_key().subject_public_key.data.as_ref(), publique);
    }

    #[test]
    fn empreinte_par_groupes_de_quatre() {
        assert_eq!(
            empreinte_sha256(b"abc"),
            "BA78 16BF 8F01 CFEA 4141 40DE 5DAE 2223 B003 61A3 9617 7A9C B410 FF61 F200 15AD"
        );
    }
}
