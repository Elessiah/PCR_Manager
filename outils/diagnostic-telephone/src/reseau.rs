//! Adresses d'écoute et filtre des adresses sources (`docs/saisie-telephone.md` § 4.1).
//!
//! Le serveur n'écoute jamais sur `0.0.0.0` ni `::` : seulement sur les adresses IPv4 privées
//! (RFC 1918) des interfaces actives, et sur l'adresse IPv6 lien local (`fe80::/10`) des mêmes
//! interfaces. Une connexion n'est acceptée que si sa source est dans le même sous-réseau
//! (IPv4) ou sur la même interface (IPv6 lien local).

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

/// Une adresse locale sur laquelle le diagnostic peut écouter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AdresseLocale {
    pub interface: String,
    pub ip: IpAddr,
    pub prefixe: u8,
    /// Index de l'interface (identifiant de zone IPv6).
    pub index: u32,
}

impl AdresseLocale {
    pub fn famille(&self) -> &'static str {
        famille(&self.ip)
    }
}

pub fn famille(ip: &IpAddr) -> &'static str {
    match ip {
        IpAddr::V4(_) => "IPv4",
        IpAddr::V6(v6) if v6.to_ipv4_mapped().is_some() => "IPv4",
        IpAddr::V6(_) => "IPv6",
    }
}

/// Adresse IPv4 écrite en IPv6 (`::ffff:a.b.c.d`) ramenée à sa forme IPv4.
pub fn ip_canonique(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        v4 => v4,
    }
}

/// RFC 1918 : 10/8, 172.16/12, 192.168/16.
pub fn est_ipv4_privee(ip: Ipv4Addr) -> bool {
    ip.is_private()
}

pub fn est_lien_local_v6(ip: &Ipv6Addr) -> bool {
    (ip.segments()[0] & 0xffc0) == 0xfe80
}

/// Plage du partage de connexion de l'iPhone (172.20.10.0/28, constatée sur iOS ; le
/// diagnostic affiche les adresses pour le confirmer).
pub fn est_partage_connexion_iphone(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    o[0] == 172 && o[1] == 20 && o[2] == 10 && o[3] < 16
}

/// Adresse de l'iPhone qui partage sa connexion (passerelle de 172.20.10.0/28) : seule source
/// autorisée à télécharger le profil (décision 12 : l'iPhone et le Mac seuls).
pub const PASSERELLE_PARTAGE_CONNEXION: Ipv4Addr = Ipv4Addr::new(172, 20, 10, 1);

/// Autres appareils vus récemment sur le partage de connexion, d'après la sortie de
/// `arp -an -i <interface>` : adresses de 172.20.10.0/28 avec une adresse matérielle connue,
/// hors iPhone (passerelle), hors Mac (`propre`), hors adresses de réseau et de diffusion.
/// Le cache ARP peut garder un appareil parti depuis quelques minutes : simple alerte.
pub fn autres_appareils_partage(sortie_arp: &str, propre: Ipv4Addr) -> usize {
    let mut vus: Vec<Ipv4Addr> = Vec::new();
    for ligne in sortie_arp.lines() {
        let Some(ip) = ligne
            .split_once('(')
            .and_then(|(_, r)| r.split_once(')'))
            .and_then(|(ip, _)| ip.parse::<Ipv4Addr>().ok())
        else {
            continue;
        };
        let o = ip.octets()[3];
        let incomplet = ligne.contains("(incomplete)") || ligne.contains("ff:ff:ff:ff:ff:ff");
        if est_partage_connexion_iphone(ip)
            && !incomplet
            && ip != PASSERELLE_PARTAGE_CONNEXION
            && ip != propre
            && o != 0
            && o != 15
            && !vus.contains(&ip)
        {
            vus.push(ip);
        }
    }
    vus.len()
}

fn masque_v4(prefixe: u8) -> u32 {
    if prefixe == 0 {
        0
    } else {
        u32::MAX << (32 - u32::from(prefixe.min(32)))
    }
}

pub fn meme_sous_reseau_v4(a: Ipv4Addr, b: Ipv4Addr, prefixe: u8) -> bool {
    let m = masque_v4(prefixe);
    (u32::from(a) & m) == (u32::from(b) & m)
}

/// La source `pair` peut-elle parler au serveur qui écoute sur `locale` ?
/// - IPv4 : même sous-réseau que l'adresse locale (préfixe d'au moins /8) et source privée
///   (ou boucle locale si l'écoute elle-même est en boucle locale, cas des tests) ;
/// - IPv6 : source `fe80::/10` sur la même interface (identifiant de zone) ;
/// - tout le reste (adresse publique, autre sous-réseau, IPv6 global) est refusé.
pub fn source_autorisee(locale: &AdresseLocale, pair: &SocketAddr) -> bool {
    match (locale.ip, pair) {
        (IpAddr::V4(l), SocketAddr::V4(p)) => {
            let p = *p.ip();
            let privee =
                (est_ipv4_privee(l) && est_ipv4_privee(p)) || (l.is_loopback() && p.is_loopback());
            locale.prefixe >= 8 && privee && meme_sous_reseau_v4(l, p, locale.prefixe)
        }
        (IpAddr::V6(l), SocketAddr::V6(p)) => {
            if l.is_loopback() {
                return p.ip().is_loopback();
            }
            est_lien_local_v6(&l) && est_lien_local_v6(p.ip()) && p.scope_id() == locale.index
        }
        _ => false,
    }
}

/// Interface telle que lue dans le système : (nom, ip, préfixe, index, active, point à point).
pub type InterfaceBrute = (String, IpAddr, u8, Option<u32>, bool, bool);

/// Garde les adresses utilisables pour l'écoute : IPv4 privées des interfaces actives (hors
/// boucle locale et liaisons point à point, p. ex. VPN), puis l'adresse IPv6 lien local de
/// ces mêmes interfaces seulement (pas `awdl0`, `utun*`… qui n'ont pas d'IPv4 privée).
pub fn filtrer(interfaces: &[InterfaceBrute]) -> Vec<AdresseLocale> {
    let mut v4: Vec<AdresseLocale> = interfaces
        .iter()
        .filter(|(_, ip, p, _, actif, p2p)| {
            *actif && !*p2p && *p >= 8 && matches!(ip, IpAddr::V4(a) if est_ipv4_privee(*a))
        })
        .map(|(n, ip, p, i, _, _)| AdresseLocale {
            interface: n.clone(),
            ip: *ip,
            prefixe: *p,
            index: i.unwrap_or(0),
        })
        .collect();
    let mut v6: Vec<AdresseLocale> = interfaces
        .iter()
        .filter(|(n, ip, _, i, actif, p2p)| {
            *actif
                && !*p2p
                && i.is_some()
                && matches!(ip, IpAddr::V6(a) if est_lien_local_v6(a))
                && v4.iter().any(|a| &a.interface == n)
        })
        .map(|(n, ip, p, i, _, _)| AdresseLocale {
            interface: n.clone(),
            ip: *ip,
            prefixe: *p,
            index: i.unwrap_or(0),
        })
        .collect();
    // Une seule adresse lien local par interface.
    v6.dedup_by(|a, b| a.interface == b.interface);
    v4.append(&mut v6);
    v4
}

/// Lit les interfaces du système et applique `filtrer`.
pub fn adresses_locales() -> std::io::Result<Vec<AdresseLocale>> {
    let brutes: Vec<_> = if_addrs::get_if_addrs()?
        .into_iter()
        .filter(|i| !i.is_loopback())
        .map(|i| {
            let actif = matches!(i.oper_status, if_addrs::IfOperStatus::Up);
            let (ip, p) = match &i.addr {
                if_addrs::IfAddr::V4(a) => (IpAddr::V4(a.ip), a.prefixlen),
                if_addrs::IfAddr::V6(a) => (IpAddr::V6(a.ip), a.prefixlen),
            };
            (i.name.clone(), ip, p, i.index, actif, i.is_p2p)
        })
        .collect();
    Ok(filtrer(&brutes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::{SocketAddrV4, SocketAddrV6};

    fn v4(a: [u8; 4], p: u8) -> AdresseLocale {
        AdresseLocale {
            interface: "en0".into(),
            ip: IpAddr::V4(a.into()),
            prefixe: p,
            index: 4,
        }
    }

    fn pair4(a: [u8; 4]) -> SocketAddr {
        SocketAddr::V4(SocketAddrV4::new(a.into(), 50000))
    }

    fn ll(s: &str) -> Ipv6Addr {
        s.parse().unwrap()
    }

    #[test]
    fn ipv4_meme_sous_reseau_prive_seulement() {
        let l = v4([192, 168, 1, 20], 24);
        assert!(source_autorisee(&l, &pair4([192, 168, 1, 33])));
        assert!(
            !source_autorisee(&l, &pair4([192, 168, 2, 33])),
            "autre sous-réseau"
        );
        assert!(
            !source_autorisee(&l, &pair4([8, 8, 8, 8])),
            "adresse publique"
        );
        assert!(
            !source_autorisee(&l, &pair4([127, 0, 0, 1])),
            "boucle locale vers une écoute LAN"
        );
        let hotspot = v4([172, 20, 10, 2], 28);
        assert!(source_autorisee(&hotspot, &pair4([172, 20, 10, 1])));
        assert!(!source_autorisee(&hotspot, &pair4([172, 20, 10, 17])));
    }

    #[test]
    fn prefixe_trop_large_refuse() {
        let l = v4([10, 0, 0, 5], 4);
        assert!(!source_autorisee(&l, &pair4([10, 0, 0, 6])));
    }

    #[test]
    fn ipv6_lien_local_meme_interface_seulement() {
        let l = AdresseLocale {
            interface: "en0".into(),
            ip: IpAddr::V6(ll("fe80::1")),
            prefixe: 64,
            index: 4,
        };
        let ok = SocketAddr::V6(SocketAddrV6::new(ll("fe80::abcd"), 5, 0, 4));
        let autre_if = SocketAddr::V6(SocketAddrV6::new(ll("fe80::abcd"), 5, 0, 7));
        let global = SocketAddr::V6(SocketAddrV6::new(ll("2001:db8::1"), 5, 0, 4));
        let ula = SocketAddr::V6(SocketAddrV6::new(ll("fd00::1"), 5, 0, 4));
        assert!(source_autorisee(&l, &ok));
        assert!(!source_autorisee(&l, &autre_if));
        assert!(!source_autorisee(&l, &global));
        assert!(!source_autorisee(&l, &ula));
        assert!(
            !source_autorisee(&l, &pair4([192, 168, 1, 2])),
            "famille différente"
        );
    }

    #[test]
    fn boucle_locale_seulement_pour_une_ecoute_en_boucle_locale() {
        let l = v4([127, 0, 0, 1], 8);
        assert!(source_autorisee(&l, &pair4([127, 0, 0, 1])));
        assert!(!source_autorisee(&l, &pair4([192, 168, 1, 1])));
    }

    #[test]
    fn partage_de_connexion_iphone() {
        assert!(est_partage_connexion_iphone(Ipv4Addr::new(172, 20, 10, 2)));
        assert!(est_partage_connexion_iphone(Ipv4Addr::new(172, 20, 10, 14)));
        assert!(!est_partage_connexion_iphone(Ipv4Addr::new(
            172, 20, 10, 16
        )));
        assert!(!est_partage_connexion_iphone(Ipv4Addr::new(192, 168, 1, 2)));
    }

    #[test]
    fn autres_appareils_sur_le_partage_de_connexion() {
        let propre = Ipv4Addr::new(172, 20, 10, 2);
        let seul = "? (172.20.10.1) at 2:f:b5:aa:bb:cc on en0 ifscope [ethernet]
                    ? (172.20.10.15) at ff:ff:ff:ff:ff:ff on en0 ifscope [ethernet]
                    ? (172.20.10.2) at 8c:85:90:1:2:3 on en0 ifscope permanent [ethernet]
                    ? (172.20.10.9) at (incomplete) on en0 ifscope [ethernet]
                    ? (224.0.0.251) at 1:0:5e:0:0:fb on en0 ifscope permanent [ethernet]
";
        assert_eq!(autres_appareils_partage(seul, propre), 0);
        let intrus = format!(
            "{seul}? (172.20.10.3) at 3a:1:2:3:4:5 on en0 ifscope [ethernet]
             ? (172.20.10.3) at 3a:1:2:3:4:5 on en0 ifscope [ethernet]
             ? (172.20.10.7) at 3a:1:2:3:4:6 on en0 ifscope [ethernet]
             ? (192.168.1.4) at 3a:1:2:3:4:7 on en1 ifscope [ethernet]
"
        );
        assert_eq!(autres_appareils_partage(&intrus, propre), 2);
        assert_eq!(autres_appareils_partage("", propre), 0);
        assert_eq!(
            autres_appareils_partage("n'importe quoi (pas une ip)", propre),
            0
        );
    }

    #[test]
    fn filtrage_des_interfaces() {
        let i = |n: &str, ip: &str, p: u8, idx: u32, actif: bool, p2p: bool| {
            (
                n.to_string(),
                ip.parse::<IpAddr>().unwrap(),
                p,
                Some(idx),
                actif,
                p2p,
            )
        };
        let brutes = vec![
            i("en0", "192.168.1.20", 24, 4, true, false),
            i("en0", "fe80::1c2d", 64, 4, true, false),
            i("en0", "fe80::9999", 64, 4, true, false),
            i("en0", "2a01:cb00::5", 64, 4, true, false),
            i("en0", "fd12::5", 64, 4, true, false),
            i("awdl0", "fe80::aaaa", 64, 9, true, false),
            i("utun0", "10.8.0.2", 24, 12, true, true),
            i("en1", "203.0.113.4", 24, 5, true, false),
            i("en2", "10.0.0.3", 8, 6, false, false),
        ];
        let r = filtrer(&brutes);
        let vus: Vec<String> = r
            .iter()
            .map(|a| format!("{}:{}", a.interface, a.ip))
            .collect();
        assert_eq!(vus, vec!["en0:192.168.1.20", "en0:fe80::1c2d"]);
        assert!(r.iter().all(|a| !a.ip.is_unspecified()));
    }

    #[test]
    fn familles() {
        assert_eq!(famille(&"192.168.1.1".parse().unwrap()), "IPv4");
        assert_eq!(famille(&"fe80::1".parse().unwrap()), "IPv6");
        assert_eq!(famille(&"::ffff:192.168.1.1".parse().unwrap()), "IPv4");
        assert_eq!(
            ip_canonique("::ffff:172.20.10.1".parse().unwrap()),
            "172.20.10.1".parse::<IpAddr>().unwrap()
        );
        assert_eq!(
            ip_canonique("fe80::1".parse().unwrap()),
            "fe80::1".parse::<IpAddr>().unwrap()
        );
    }
}
