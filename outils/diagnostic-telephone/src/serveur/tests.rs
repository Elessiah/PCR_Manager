use super::*;
use crate::certificats::{self, Contrainte};
use std::io::Read;
use std::net::{Ipv4Addr, TcpStream};
use std::sync::mpsc::{self, Receiver};

use rustls::pki_types::ServerName;
use rustls::{ClientConfig, ClientConnection, RootCertStore};

const NOM: &str = "mac-test";
const IP_CERT: Ipv4Addr = Ipv4Addr::new(192, 168, 1, 20);
/// Source attendue du profil dans les tests (le client de test est en boucle locale).
const LOCAL: Option<IpAddr> = Some(IpAddr::V4(Ipv4Addr::LOCALHOST));

fn boucle() -> AdresseLocale {
    AdresseLocale {
        interface: "lo0".into(),
        ip: IpAddr::V4(Ipv4Addr::LOCALHOST),
        prefixe: 8,
        index: 1,
    }
}

fn jeux() -> Vec<JeuCertificats> {
    let t = time::OffsetDateTime::now_utc();
    Contrainte::TOUTES
        .iter()
        .map(|c| certificats::generer(NOM, &[IP_CERT], *c, t).unwrap())
        .collect()
}

struct Banc {
    serveur: Serveur,
    rx: Receiver<Evenement>,
    autorites: Vec<Vec<u8>>,
}

impl Banc {
    fn nouveau() -> Banc {
        let jeux = jeux();
        let autorites = jeux.iter().map(|j| j.autorite_der.clone()).collect();
        let (tx, rx) = mpsc::channel();
        let serveur = Serveur::lancer(
            Config {
                nom_hote: format!("{NOM}.local"),
                ipv4_certificat: vec![IP_CERT],
                adresses: vec![boucle()],
                port_principal: 0,
                jeux,
            },
            tx,
        )
        .unwrap();
        Banc {
            serveur,
            rx,
            autorites,
        }
    }

    fn port(&self, c: Contrainte) -> u16 {
        self.serveur.ecoutes.iter().find(|e| e.2 == c).unwrap().1
    }

    fn evenements(&self) -> Vec<Evenement> {
        thread::sleep(Duration::from_millis(100));
        self.rx.try_iter().collect()
    }
}

fn client(autorite: &[u8]) -> Arc<ClientConfig> {
    let mut racines = RootCertStore::empty();
    racines
        .add(CertificateDer::from(autorite.to_vec()))
        .unwrap();
    let fournisseur = super::fournisseur();
    Arc::new(
        ClientConfig::builder_with_provider(fournisseur)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_root_certificates(racines)
            .with_no_client_auth(),
    )
}

/// Envoie une requête brute en HTTPS ; renvoie la réponse complète, ou l'erreur TLS.
fn https(autorite: &[u8], port: u16, requete: &str) -> Result<String, String> {
    let nom = ServerName::try_from(format!("{NOM}.local")).unwrap();
    let mut conn = ClientConnection::new(client(autorite), nom).map_err(|e| e.to_string())?;
    let mut tcp = TcpStream::connect(("127.0.0.1", port)).map_err(|e| e.to_string())?;
    tcp.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    while conn.is_handshaking() {
        conn.complete_io(&mut tcp).map_err(|e| e.to_string())?;
    }
    let mut flux = rustls::Stream::new(&mut conn, &mut tcp);
    flux.write_all(requete.as_bytes())
        .map_err(|e| e.to_string())?;
    let mut rep = Vec::new();
    let _ = flux.read_to_end(&mut rep);
    Ok(String::from_utf8_lossy(&rep).into_owned())
}

fn get(chemin: &str, hote: &str) -> String {
    format!("GET {chemin} HTTP/1.1\r\nHost: {hote}\r\n\r\n")
}

fn post(chemin: &str, hote: &str, origine: Option<&str>, corps: &str) -> String {
    let o = origine
        .map(|o| format!("Origin: {o}\r\n"))
        .unwrap_or_default();
    format!(
        "POST {chemin} HTTP/1.1\r\nHost: {hote}\r\n{o}Content-Length: {}\r\n\r\n{corps}",
        corps.len()
    )
}

#[test]
fn demarrer_refuse_les_adresses_non_privees_et_l_absence_d_adresse() {
    for adresses in [
        vec![],
        vec![boucle()],
        vec![AdresseLocale {
            interface: "en0".into(),
            ip: "8.8.8.8".parse().unwrap(),
            prefixe: 24,
            index: 4,
        }],
    ] {
        let (tx, _rx) = mpsc::channel();
        let r = Serveur::demarrer(
            Config {
                nom_hote: "mac.local".into(),
                ipv4_certificat: vec![],
                adresses,
                port_principal: 0,
                jeux: vec![],
            },
            tx,
        );
        assert!(r.is_err());
    }
    let ok = |ip: &str| {
        adresse_ecoute_autorisee(&AdresseLocale {
            interface: "en0".into(),
            ip: ip.parse().unwrap(),
            prefixe: 24,
            index: 4,
        })
    };
    assert!(ok("192.168.1.2"));
    assert!(ok("fe80::1"));
    assert!(!ok("0.0.0.0"));
    assert!(!ok("::"));
    assert!(!ok("127.0.0.1"));
    assert!(!ok("2001:db8::1"));
}

#[test]
fn page_servie_avec_en_tetes_de_securite_et_sans_cors() {
    let b = Banc::nouveau();
    let p = b.port(Contrainte::Aucune);
    let hote = format!("{NOM}.local:{p}");
    let r = https(&b.autorites[0], p, &get("/", &hote)).unwrap();
    assert!(r.starts_with("HTTP/1.1 200"), "{r}");
    assert!(r.contains("Content-Security-Policy: default-src 'self'; script-src 'self'"));
    assert!(r.contains("frame-ancestors 'none'"));
    assert!(r.contains(&format!(
        "https://{NOM}.local:{}",
        b.port(Contrainte::Incompatible)
    )));
    assert!(r.contains("X-Content-Type-Options: nosniff"));
    assert!(!r.to_ascii_lowercase().contains("access-control-"));
    assert!(r.contains("<title>PCR Manager"));

    let r = https(&b.autorites[0], p, &get("/diag/config.json", &hote)).unwrap();
    assert!(r.contains("Cache-Control: no-store"));
    assert!(r.contains(&format!("\"hote\":\"{NOM}.local\"")));
    assert!(r.contains("\"ipv4\":[\"192.168.1.20\"]"));

    // Par l'adresse IP du certificat (Host = IP).
    let r = https(
        &b.autorites[0],
        p,
        &get("/diag/ping", &format!("192.168.1.20:{p}")),
    )
    .unwrap();
    assert!(r.starts_with("HTTP/1.1 204"), "{r}");
    let ev = b.evenements();
    assert!(ev.iter().any(|e| matches!(
        e,
        Evenement::PoigneeReussie {
            famille: "IPv4",
            ..
        }
    )));
}

#[test]
fn hote_origine_et_methodes_controles() {
    let b = Banc::nouveau();
    let p = b.port(Contrainte::Aucune);
    let hote = format!("{NOM}.local:{p}");
    let ca = &b.autorites[0];

    let r = https(ca, p, &get("/", &format!("evil.example:{p}"))).unwrap();
    assert!(r.starts_with("HTTP/1.1 421"), "{r}");
    let r = https(ca, p, &get("/", &format!("{NOM}.local:1"))).unwrap();
    assert!(r.starts_with("HTTP/1.1 421"), "mauvais port : {r}");

    let r = https(ca, p, &get("/diag/resultat", &hote)).unwrap();
    assert!(r.starts_with("HTTP/1.1 405"), "{r}");
    let r = https(ca, p, &post("/diag/resultat", &hote, None, "PCR-P1 v1")).unwrap();
    assert!(r.starts_with("HTTP/1.1 403"), "sans Origin : {r}");
    let r = https(
        ca,
        p,
        &post(
            "/diag/resultat",
            &hote,
            Some("https://evil.example"),
            "PCR-P1 v1",
        ),
    )
    .unwrap();
    assert!(r.starts_with("HTTP/1.1 403"), "{r}");
    let r = https(
        ca,
        p,
        &post("/", &hote, Some(&format!("https://{hote}")), ""),
    )
    .unwrap();
    assert!(r.starts_with("HTTP/1.1 405"), "{r}");

    let origine = format!("https://{hote}");
    let r = https(
        ca,
        p,
        &post("/diag/resultat", &hote, Some(&origine), "<script>"),
    )
    .unwrap();
    assert!(r.starts_with("HTTP/1.1 400"), "code invalide : {r}");
    let r = https(
        ca,
        p,
        &post(
            "/diag/resultat",
            &hote,
            Some(&origine),
            "PCR-P1 v1 iOS=18.1 SC=1",
        ),
    )
    .unwrap();
    assert!(r.starts_with("HTTP/1.1 204"), "{r}");
    let r = https(ca, p, &post("/diag/connexion", &hote, Some(&origine), "")).unwrap();
    assert!(
        r.contains("{\"famille\":\"IPv4\",\"hote\":\"local\"}"),
        "{r}"
    );

    assert_eq!(
        b.serveur.resultats(),
        vec!["PCR-P1 v1 iOS=18.1 SC=1".to_string()]
    );
    let ev = b.evenements();
    assert!(ev.contains(&Evenement::ResultatRecu {
        code: "PCR-P1 v1 iOS=18.1 SC=1".into(),
        famille: "IPv4",
    }));
    assert!(ev.contains(&Evenement::HoteRefuse { port: p }));
    assert!(ev.contains(&Evenement::OrigineRefusee { port: p }));
    // Aucun événement ne transporte une adresse ou un chemin reçu.
    let texte = format!("{ev:?}");
    assert!(!texte.contains("127.0.0.1") && !texte.contains("evil") && !texte.contains("<script>"));
}

#[test]
fn ports_de_sonde_ne_servent_que_le_ping() {
    let b = Banc::nouveau();
    let p = b.port(Contrainte::Compatible);
    let hote = format!("{NOM}.local:{p}");
    let r = https(&b.autorites[1], p, &get("/diag/ping", &hote)).unwrap();
    assert!(r.starts_with("HTTP/1.1 204"), "{r}");
    let r = https(&b.autorites[1], p, &get("/diag/config.json", &hote)).unwrap();
    assert!(r.starts_with("HTTP/1.1 404"), "{r}");
    let r = https(&b.autorites[1], p, &get("/diag.js", &hote)).unwrap();
    assert!(r.starts_with("HTTP/1.1 404"), "{r}");
}

#[test]
fn name_constraints_appliquees_par_un_verificateur_rfc_5280() {
    // webpki applique Name Constraints : l'autorité compatible est acceptée, l'incompatible
    // refusée — c'est exactement ce que le téléphone doit montrer s'il applique l'extension.
    let b = Banc::nouveau();
    let ok = b.port(Contrainte::Compatible);
    assert!(
        https(
            &b.autorites[1],
            ok,
            &get("/diag/ping", &format!("{NOM}.local:{ok}"))
        )
        .is_ok()
    );
    let ko = b.port(Contrainte::Incompatible);
    let e = https(
        &b.autorites[2],
        ko,
        &get("/diag/ping", &format!("{NOM}.local:{ko}")),
    )
    .unwrap_err();
    assert!(
        e.to_lowercase().contains("name") || e.to_lowercase().contains("constraint"),
        "{e}"
    );
    // Un certificat d'une autre autorité est refusé (pas de confiance croisée).
    assert!(https(&b.autorites[0], ok, &get("/diag/ping", "x")).is_err());
    let ev = b.evenements();
    // Le refus du téléphone (alerte TLS de certificat) est compté comme tel.
    assert!(ev.iter().any(|e| matches!(
        e,
        Evenement::PoigneeEchouee { port, refus_certificat: true, .. } if *port == ko
    )));
}

#[test]
fn fermeture_sans_poignee_n_est_pas_un_refus_de_certificat() {
    let b = Banc::nouveau();
    let p = b.port(Contrainte::Incompatible);
    // Préconnexion abandonnée : connexion TCP ouverte puis fermée sans TLS.
    drop(TcpStream::connect(("127.0.0.1", p)).unwrap());
    thread::sleep(Duration::from_millis(300));
    let ev = b.evenements();
    assert!(ev.iter().any(|e| matches!(
        e,
        Evenement::PoigneeEchouee { port, refus_certificat: false, .. } if *port == p
    )));
    assert!(!ev.iter().any(|e| matches!(
        e,
        Evenement::PoigneeEchouee {
            refus_certificat: true,
            ..
        }
    )));
}

#[test]
fn page_ouverte_par_ip_reconnue_exactement() {
    let b = Banc::nouveau();
    let p = b.port(Contrainte::Aucune);
    for (hote, attendu) in [
        (format!("{NOM}.local:{p}"), "local"),
        (format!("{IP_CERT}:{p}"), "ip"),
    ] {
        let o = format!("https://{hote}");
        let r = https(
            &b.autorites[0],
            p,
            &post("/diag/connexion", &hote, Some(&o), ""),
        )
        .unwrap();
        assert!(
            r.contains(&format!("\"hote\":\"{attendu}\"")),
            "{hote} : {r}"
        );
    }
    assert_eq!(hote_sans_port("mac.local:47820"), "mac.local");
    assert_eq!(hote_sans_port("192.168.1.20:47820"), "192.168.1.20");
    assert_eq!(hote_sans_port("[fe80::1]:47820"), "fe80::1");
    assert_eq!(hote_sans_port("mac.local"), "mac.local");
    // Un nom tout en chiffres ne doit plus être confondu avec un préfixe d'adresse IP.
    assert_ne!(hote_sans_port("192.168.1.20:47820"), "192.local");
}

#[test]
fn connexion_muette_liberee_a_l_arret_et_limite_signalee() {
    let mut b = Banc::nouveau();
    let p = b.port(Contrainte::Aucune);
    let muettes: Vec<TcpStream> = (0..CONNEXIONS_MAX + 2)
        .map(|_| TcpStream::connect(("127.0.0.1", p)).unwrap())
        .collect();
    thread::sleep(Duration::from_millis(400));
    assert!(b.serveur.contexte.actives.load(Ordering::SeqCst) <= CONNEXIONS_MAX);
    let ev = b.evenements();
    assert!(ev.contains(&Evenement::LimiteConnexions));
    let debut = Instant::now();
    b.serveur.arreter();
    // Les fils de connexion voient l'arrêt en moins d'une tranche de `FluxBorne`.
    while b.serveur.contexte.actives.load(Ordering::SeqCst) > 0 {
        assert!(
            debut.elapsed() < Duration::from_secs(3),
            "connexions encore actives"
        );
        thread::sleep(Duration::from_millis(20));
    }
    drop(muettes);
}

#[test]
fn ecoute_ipv6_impossible_ignoree_mais_pas_ipv4() {
    let v6 = AdresseLocale {
        interface: "absente".into(),
        ip: "fe80::dead:beef:1".parse().unwrap(),
        prefixe: 64,
        index: 0,
    };
    let (tx, rx) = mpsc::channel();
    let s = Serveur::lancer(
        Config {
            nom_hote: format!("{NOM}.local"),
            ipv4_certificat: vec![IP_CERT],
            adresses: vec![boucle(), v6.clone()],
            port_principal: 0,
            jeux: jeux(),
        },
        tx,
    )
    .expect("IPv4 suffit");
    assert!(s.ecoutes.iter().all(|e| e.0.ip.is_ipv4()));
    assert!(
        rx.try_iter()
            .any(|e| matches!(e, Evenement::EcouteIgnoree { .. }))
    );
    drop(s);
    // Sans aucune écoute ouverte : erreur.
    let (tx, _rx) = mpsc::channel();
    assert!(
        Serveur::lancer(
            Config {
                nom_hote: format!("{NOM}.local"),
                ipv4_certificat: vec![IP_CERT],
                adresses: vec![v6],
                port_principal: 0,
                jeux: jeux(),
            },
            tx,
        )
        .is_err()
    );
    // Une IPv4 qui ne s'ouvre pas reste une erreur.
    let absente = AdresseLocale {
        interface: "absente".into(),
        ip: IpAddr::V4(Ipv4Addr::new(192, 0, 2, 77)),
        prefixe: 24,
        index: 0,
    };
    let (tx, _rx) = mpsc::channel();
    assert!(
        Serveur::lancer(
            Config {
                nom_hote: format!("{NOM}.local"),
                ipv4_certificat: vec![IP_CERT],
                adresses: vec![boucle(), absente],
                port_principal: 0,
                jeux: jeux(),
            },
            tx,
        )
        .is_err()
    );
}

#[test]
fn cle_serveur_deplacee_vers_rustls() {
    let mut j = jeux().remove(0);
    assert!(!j.cle_serveur_pkcs8.is_empty());
    config_tls(&mut j).unwrap();
    assert!(j.cle_serveur_pkcs8.is_empty(), "aucune copie gardée");
}

#[test]
fn arret_libere_tous_les_ports() {
    let mut b = Banc::nouveau();
    let ports: Vec<u16> = b.serveur.ecoutes.iter().map(|e| e.1).collect();
    assert_eq!(ports.len(), 3);
    for p in &ports {
        assert!(
            TcpStream::connect(("127.0.0.1", *p)).is_ok(),
            "écoute ouverte"
        );
    }
    b.serveur.arreter();
    for p in &ports {
        assert!(
            TcpStream::connect(("127.0.0.1", *p)).is_err(),
            "port {p} fermé après l'arrêt"
        );
        assert!(
            TcpListener::bind(("127.0.0.1", *p)).is_ok(),
            "port {p} libéré"
        );
    }
    b.serveur.arreter(); // idempotent
}

#[test]
fn liberation_arrete_le_serveur() {
    let b = Banc::nouveau();
    let p = b.port(Contrainte::Aucune);
    drop(b);
    assert!(TcpStream::connect(("127.0.0.1", p)).is_err());
}

#[test]
fn codes_de_resultat() {
    assert!(est_code_resultat("PCR-P1 v1 iOS=18.1 F=SIWMAT- NC2=0"));
    assert!(!est_code_resultat(""));
    assert!(!est_code_resultat("autre chose"));
    assert!(!est_code_resultat("PCR-P1 <b>"));
    assert!(!est_code_resultat("PCR-P1 \u{e9}"));
    assert!(!est_code_resultat(&format!(
        "PCR-P1 {}",
        "a".repeat(LONGUEUR_MAX_RESULTAT)
    )));
}

#[test]
fn csp_et_config_sans_joker() {
    let csp = construire_csp(&["m.local".into(), "192.168.1.2".into()], &[1, 2, 3]);
    assert!(!csp.contains('*'));
    assert!(csp.contains("connect-src 'self' https://m.local:1 https://m.local:2 https://m.local:3 https://192.168.1.2:1"));
    assert!(!csp.contains("unsafe"));
    let j = construire_config_json("m.local", &[Ipv4Addr::new(10, 0, 0, 2)], [1, 2, 3]);
    assert_eq!(
        j,
        "{\"version\":1,\"hote\":\"m.local\",\"ipv4\":[\"10.0.0.2\"],\"ports\":{\"principal\":1,\"compatible\":2,\"incompatible\":3}}"
    );
}

#[test]
fn profil_par_partage_de_connexion_seulement() {
    let (tx, _rx) = mpsc::channel();
    let contenu = Arc::new(b"profil".to_vec());
    let r = ServeurProfil::demarrer(
        &boucle(),
        contenu.clone(),
        Duration::from_secs(5),
        tx.clone(),
    );
    assert!(r.is_err(), "boucle locale refusée");
    let lan = AdresseLocale {
        interface: "en0".into(),
        ip: "192.168.1.2".parse().unwrap(),
        prefixe: 24,
        index: 4,
    };
    assert!(ServeurProfil::demarrer(&lan, contenu, Duration::from_secs(5), tx).is_err());
}

#[test]
fn profil_servi_une_seule_fois_puis_arret() {
    let (tx, rx) = mpsc::channel();
    let contenu = Arc::new(b"<plist/>".to_vec());
    let mut s =
        ServeurProfil::lancer(&boucle(), 0, LOCAL, contenu, Duration::from_secs(10), tx).unwrap();
    let p = s.port;
    let lire = |req: String| {
        let mut t = TcpStream::connect(("127.0.0.1", p)).unwrap();
        t.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        t.write_all(req.as_bytes()).unwrap();
        let mut r = String::new();
        let _ = t.read_to_string(&mut r);
        r
    };
    let r = lire(get("/profil.mobileconfig", &format!("evil:{p}")));
    assert!(r.starts_with("HTTP/1.1 404"), "Host refusé : {r}");
    let r = lire(get("/autre", &format!("127.0.0.1:{p}")));
    assert!(r.starts_with("HTTP/1.1 404"), "{r}");
    let r = lire(get("/profil.mobileconfig", &format!("127.0.0.1:{p}")));
    assert!(r.starts_with("HTTP/1.1 200"), "{r}");
    assert!(r.contains("Content-Type: application/x-apple-aspen-config"));
    assert!(r.ends_with("<plist/>"));
    thread::sleep(Duration::from_millis(200));
    assert!(!s.actif(), "arrêt après un envoi");
    assert!(TcpStream::connect(("127.0.0.1", p)).is_err());
    let ev: Vec<_> = rx.try_iter().collect();
    assert!(ev.contains(&Evenement::ProfilTelecharge));
    s.arreter();
}

#[test]
fn profil_refuse_a_un_autre_appareil_que_l_iphone_du_partage() {
    // Seul l'iPhone (passerelle du partage) peut demander le profil : un autre appareil reçoit
    // une fermeture, le Mac prévient, et le profil reste disponible pour l'iPhone.
    let (tx, rx) = mpsc::channel();
    let iphone = Some(IpAddr::V4(Ipv4Addr::new(127, 0, 0, 2)));
    let mut s = ServeurProfil::lancer(
        &boucle(),
        0,
        iphone,
        Arc::new(b"<plist/>".to_vec()),
        Duration::from_secs(10),
        tx,
    )
    .unwrap();
    let mut t = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    t.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    let _ = t.write_all(get("/profil.mobileconfig", &format!("127.0.0.1:{}", s.port)).as_bytes());
    let mut r = String::new();
    let _ = t.read_to_string(&mut r);
    assert!(r.is_empty(), "rien n'est servi : {r}");
    thread::sleep(Duration::from_millis(200));
    assert!(s.actif(), "toujours en attente de l'iPhone");
    let ev: Vec<_> = rx.try_iter().collect();
    assert!(ev.contains(&Evenement::ProfilRefuse));
    assert!(!ev.contains(&Evenement::ProfilTelecharge));
    s.arreter();
}

#[test]
fn profil_reserve_a_la_passerelle_du_partage() {
    assert_eq!(
        reseau::PASSERELLE_PARTAGE_CONNEXION,
        Ipv4Addr::new(172, 20, 10, 1)
    );
    assert!(reseau::est_partage_connexion_iphone(
        reseau::PASSERELLE_PARTAGE_CONNEXION
    ));
}

#[test]
fn profil_client_lent_ne_bloque_ni_l_arret_ni_le_delai() {
    // Arrêt demandé pendant qu'un client muet occupe le service : retour rapide.
    let (tx, _rx) = mpsc::channel();
    let mut s = ServeurProfil::lancer(
        &boucle(),
        0,
        LOCAL,
        Arc::new(vec![]),
        Duration::from_secs(60),
        tx,
    )
    .unwrap();
    let mut lent = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    lent.write_all(b"GET /pro").unwrap();
    thread::sleep(Duration::from_millis(200));
    let debut = Instant::now();
    s.arreter();
    assert!(debut.elapsed() < Duration::from_secs(2), "arrêt immédiat");

    // Sans arrêt : le service s'éteint à la fin du délai même avec un client qui traîne.
    let (tx, rx) = mpsc::channel();
    let s = ServeurProfil::lancer(
        &boucle(),
        0,
        LOCAL,
        Arc::new(vec![]),
        Duration::from_millis(500),
        tx,
    )
    .unwrap();
    let mut lent2 = TcpStream::connect(("127.0.0.1", s.port)).unwrap();
    for _ in 0..8 {
        let _ = lent2.write_all(b"G");
        thread::sleep(Duration::from_millis(150));
    }
    thread::sleep(Duration::from_millis(400));
    assert!(!s.actif(), "délai respecté malgré le client lent");
    assert!(
        rx.try_iter()
            .any(|e| e == Evenement::ProfilArrete("délai écoulé"))
    );
    drop(lent);
}

#[test]
fn profil_arrete_apres_le_delai() {
    let (tx, rx) = mpsc::channel();
    let s = ServeurProfil::lancer(
        &boucle(),
        0,
        LOCAL,
        Arc::new(vec![]),
        Duration::from_millis(100),
        tx,
    )
    .unwrap();
    thread::sleep(Duration::from_millis(400));
    assert!(!s.actif());
    assert!(
        rx.try_iter()
            .any(|e| e == Evenement::ProfilArrete("délai écoulé"))
    );
}
