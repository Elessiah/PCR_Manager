//! Serveur TLS du diagnostic : pages statiques embarquées, aucune donnée.
//!
//! - n'écoute que sur les adresses données (jamais `0.0.0.0` / `::`), seulement après
//!   `Serveur::demarrer`, et ferme tous ses ports à `arreter` (ou à la libération) ;
//! - une requête par connexion, 15 s au total par connexion (`borne::FluxBorne`), 32
//!   connexions simultanées au plus ;
//! - contrôle `Host` (421) puis, pour les routes `POST`, `Origin` (403) ;
//! - aucun en-tête CORS, `Cache-Control: no-store` sur `/diag/*`, CSP en en-tête ;
//! - n'écrit rien sur la sortie : il émet des `Evenement` (sans adresse IP ni contenu de
//!   requête) que le programme principal affiche.

use std::io::{self, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use rustls::{ServerConfig, ServerConnection, StreamOwned};

use crate::borne::FluxBorne;
use crate::certificats::{Contrainte, JeuCertificats};
use crate::http::{self, Reponse, Requete};
use crate::reseau::{self, AdresseLocale};
use crate::web;

pub const PORT_PRINCIPAL: u16 = 47820;
pub const PORT_PROFIL: u16 = 47823;
pub const CONNEXIONS_MAX: usize = 32;
/// Durée TOTALE accordée à une connexion (poignée de main, requête et réponse comprises).
pub const DELAI_CONNEXION: Duration = Duration::from_secs(15);
pub const RESULTATS_MAX: usize = 20;
pub const LONGUEUR_MAX_RESULTAT: usize = 512;

/// Ce qui se passe sur le serveur (jamais d'adresse IP, de chemin inconnu ni de corps).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Evenement {
    SourceRefusee {
        port: u16,
        famille: &'static str,
    },
    PoigneeReussie {
        port: u16,
        famille: &'static str,
        duree_ms: u128,
    },
    PoigneeEchouee {
        port: u16,
        famille: &'static str,
        /// Vrai seulement si le téléphone a refusé le certificat (alerte TLS de certificat) ;
        /// faux pour une fermeture, un délai dépassé ou une autre erreur.
        refus_certificat: bool,
        raison: String,
    },
    /// Adresse IPv6 sur laquelle l'écoute n'a pas pu s'ouvrir (le diagnostic continue en IPv4).
    EcouteIgnoree {
        port: u16,
        raison: String,
    },
    Requete {
        port: u16,
        famille: &'static str,
        route: &'static str,
        statut: u16,
    },
    HoteRefuse {
        port: u16,
    },
    OrigineRefusee {
        port: u16,
    },
    ResultatRecu {
        code: String,
        famille: &'static str,
    },
    LimiteConnexions,
    /// Le profil a été demandé par un autre appareil que l'iPhone qui partage sa connexion :
    /// un autre appareil est connecté au partage (décision 12 : jamais servi).
    ProfilRefuse,
    ProfilTelecharge,
    ProfilArrete(&'static str),
}

/// Ports des trois autorités : principal, +1 (contrainte compatible), +2 (incompatible).
pub fn port_de(contrainte: Contrainte, principal: u16) -> u16 {
    match (contrainte, principal) {
        (_, 0) => 0,
        (Contrainte::Aucune, p) => p,
        (Contrainte::Compatible, p) => p + 1,
        (Contrainte::Incompatible, p) => p + 2,
    }
}

pub struct Config {
    /// `<nom>.local` en minuscules.
    pub nom_hote: String,
    /// Adresses IPv4 présentes dans le certificat (hôtes acceptés en plus de `nom_hote`).
    pub ipv4_certificat: Vec<std::net::Ipv4Addr>,
    pub adresses: Vec<AdresseLocale>,
    /// Port principal (`PORT_PRINCIPAL`, ou 0 dans les tests : port choisi par le système).
    pub port_principal: u16,
    pub jeux: Vec<JeuCertificats>,
}

struct Contexte {
    hotes: Vec<String>,
    csp: String,
    config_json: String,
    resultats: Mutex<Vec<String>>,
    actives: AtomicUsize,
    arret: Arc<AtomicBool>,
    evenements: Mutex<Sender<Evenement>>,
}

impl Contexte {
    fn emettre(&self, e: Evenement) {
        if let Ok(tx) = self.evenements.lock() {
            let _ = tx.send(e);
        }
    }
}

struct Ecoute {
    ecouteur: TcpListener,
    locale: AdresseLocale,
    port: u16,
    contrainte: Contrainte,
    tls: Arc<ServerConfig>,
}

pub struct Serveur {
    arret: Arc<AtomicBool>,
    fil: Option<JoinHandle<()>>,
    contexte: Arc<Contexte>,
    /// (adresse, port réel, autorité) de chaque écoute ouverte.
    pub ecoutes: Vec<(AdresseLocale, u16, Contrainte)>,
}

/// Fournisseur cryptographique *ring* (déjà utilisé par rcgen) : pure compilation Rust + C
/// portable, sans CMake. rustls le marque obsolète faute d'échange de clés post-quantique ;
/// sans objet pour un diagnostic local et jetable (à réévaluer pour le serveur du lot P2).
#[allow(deprecated)]
pub fn fournisseur() -> Arc<rustls::crypto::CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// La clé du certificat serveur est DÉPLACÉE vers rustls (aucune copie) ; `ring` la garde
/// ensuite sous sa propre forme jusqu'à la fin du programme (voir les limites du guide).
fn config_tls(jeu: &mut JeuCertificats) -> io::Result<Arc<ServerConfig>> {
    let fournisseur = fournisseur();
    let chaine = vec![
        CertificateDer::from(jeu.serveur_der.clone()),
        CertificateDer::from(jeu.autorite_der.clone()),
    ];
    let der = std::mem::take(&mut *jeu.cle_serveur_pkcs8);
    let cle = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(der));
    let mut c = ServerConfig::builder_with_provider(fournisseur)
        .with_safe_default_protocol_versions()
        .and_then(|b| b.with_no_client_auth().with_single_cert(chaine, cle))
        .map_err(|e| io::Error::other(format!("configuration TLS : {e}")))?;
    c.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(c))
}

/// Adresse sur laquelle le diagnostic a le droit d'écouter : IPv4 privée ou IPv6 lien local.
pub fn adresse_ecoute_autorisee(a: &AdresseLocale) -> bool {
    match a.ip {
        IpAddr::V4(v4) => reseau::est_ipv4_privee(v4),
        IpAddr::V6(v6) => reseau::est_lien_local_v6(&v6),
    }
}

fn adresse_socket(a: &AdresseLocale, port: u16) -> SocketAddr {
    match a.ip {
        IpAddr::V4(v4) => SocketAddr::from((v4, port)),
        IpAddr::V6(v6) => SocketAddr::V6(std::net::SocketAddrV6::new(v6, port, 0, a.index)),
    }
}

fn construire_csp(hotes: &[String], ports: &[u16]) -> String {
    let mut origines = Vec::new();
    for h in hotes {
        for p in ports {
            origines.push(format!("https://{h}:{p}"));
        }
    }
    format!(
        "default-src 'self'; script-src 'self'; style-src 'self'; connect-src 'self' {}; \
         img-src 'self' blob:; media-src 'self' blob: mediastream:; worker-src 'self'; \
         manifest-src 'self'; object-src 'none'; base-uri 'none'; form-action 'none'; \
         frame-ancestors 'none'",
        origines.join(" ")
    )
}

fn construire_config_json(nom_hote: &str, ipv4: &[std::net::Ipv4Addr], ports: [u16; 3]) -> String {
    let ips: Vec<String> = ipv4.iter().map(|i| format!("\"{i}\"")).collect();
    format!(
        "{{\"version\":1,\"hote\":\"{nom_hote}\",\"ipv4\":[{}],\"ports\":{{\"principal\":{},\"compatible\":{},\"incompatible\":{}}}}}",
        ips.join(","),
        ports[0],
        ports[1],
        ports[2]
    )
}

impl Serveur {
    /// Ouvre les écoutes. Refuse toute adresse qui n'est ni IPv4 privée ni IPv6 lien local.
    pub fn demarrer(config: Config, evenements: Sender<Evenement>) -> io::Result<Serveur> {
        if config.adresses.is_empty() || !config.adresses.iter().all(adresse_ecoute_autorisee) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "aucune adresse de réseau local privée utilisable",
            ));
        }
        Self::lancer(config, evenements)
    }

    fn lancer(mut config: Config, evenements: Sender<Evenement>) -> io::Result<Serveur> {
        let mut ecoutes = Vec::new();
        for jeu in &mut config.jeux {
            let tls = config_tls(jeu)?;
            let port = port_de(jeu.contrainte, config.port_principal);
            let mut ouvertes = 0;
            for a in &config.adresses {
                match ouvrir(a, port) {
                    Ok((ecouteur, port)) => {
                        ouvertes += 1;
                        ecoutes.push(Ecoute {
                            ecouteur,
                            locale: a.clone(),
                            port,
                            contrainte: jeu.contrainte,
                            tls: tls.clone(),
                        });
                    }
                    // Une adresse IPv6 lien local encore « provisoire » (ou dupliquée) ne doit
                    // pas empêcher le diagnostic en IPv4.
                    Err(e) if a.ip.is_ipv6() => {
                        let _ = evenements.send(Evenement::EcouteIgnoree {
                            port,
                            raison: e.to_string(),
                        });
                    }
                    Err(e) => return Err(e),
                }
            }
            if ouvertes == 0 {
                return Err(io::Error::new(
                    io::ErrorKind::AddrNotAvailable,
                    format!("aucune écoute ouverte sur le port {port}"),
                ));
            }
        }
        let mut hotes = vec![config.nom_hote.clone()];
        hotes.extend(config.ipv4_certificat.iter().map(|i| i.to_string()));
        let port_reel = |c: Contrainte| {
            ecoutes
                .iter()
                .find(|e| e.contrainte == c)
                .map(|e| e.port)
                .unwrap_or(0)
        };
        let ports = [
            port_reel(Contrainte::Aucune),
            port_reel(Contrainte::Compatible),
            port_reel(Contrainte::Incompatible),
        ];
        let arret = Arc::new(AtomicBool::new(false));
        let contexte = Arc::new(Contexte {
            csp: construire_csp(&hotes, &ports),
            config_json: construire_config_json(&config.nom_hote, &config.ipv4_certificat, ports),
            hotes,
            resultats: Mutex::new(Vec::new()),
            actives: AtomicUsize::new(0),
            arret: arret.clone(),
            evenements: Mutex::new(evenements),
        });
        let resume = ecoutes
            .iter()
            .map(|e| (e.locale.clone(), e.port, e.contrainte))
            .collect();
        let fil = {
            let arret = arret.clone();
            let contexte = contexte.clone();
            thread::Builder::new()
                .name("diagnostic-ecoute".into())
                .spawn(move || boucle_acceptation(ecoutes, arret, contexte))?
        };
        Ok(Serveur {
            arret,
            fil: Some(fil),
            contexte,
            ecoutes: resume,
        })
    }

    /// Codes de résultat reçus des téléphones (au plus `RESULTATS_MAX`).
    pub fn resultats(&self) -> Vec<String> {
        self.contexte
            .resultats
            .lock()
            .map(|r| r.clone())
            .unwrap_or_default()
    }

    /// Ferme toutes les écoutes (les ports sont libérés au retour).
    pub fn arreter(&mut self) {
        self.arret.store(true, Ordering::SeqCst);
        if let Some(f) = self.fil.take() {
            let _ = f.join();
        }
    }
}

impl Drop for Serveur {
    fn drop(&mut self) {
        self.arreter();
    }
}

fn ouvrir(a: &AdresseLocale, port: u16) -> io::Result<(TcpListener, u16)> {
    let ecouteur = TcpListener::bind(adresse_socket(a, port))?;
    ecouteur.set_nonblocking(true)?;
    let port = ecouteur.local_addr()?.port();
    Ok((ecouteur, port))
}

/// Le téléphone a-t-il refusé le certificat (alerte TLS de la famille « certificat ») ?
/// Une fermeture, un délai dépassé ou une préconnexion abandonnée ne comptent pas.
pub fn est_refus_certificat(e: &io::Error) -> bool {
    use rustls::AlertDescription as A;
    let Some(rustls::Error::AlertReceived(alerte)) =
        e.get_ref().and_then(|i| i.downcast_ref::<rustls::Error>())
    else {
        return false;
    };
    matches!(
        alerte,
        A::BadCertificate
            | A::UnsupportedCertificate
            | A::CertificateRevoked
            | A::CertificateExpired
            | A::CertificateUnknown
            | A::UnknownCA
            | A::AccessDenied
    )
}

fn boucle_acceptation(ecoutes: Vec<Ecoute>, arret: Arc<AtomicBool>, ctx: Arc<Contexte>) {
    while !arret.load(Ordering::SeqCst) {
        let mut activite = false;
        for e in &ecoutes {
            match e.ecouteur.accept() {
                Ok((flux, pair)) => {
                    activite = true;
                    if ctx.actives.load(Ordering::SeqCst) >= CONNEXIONS_MAX {
                        ctx.emettre(Evenement::LimiteConnexions);
                        drop(flux);
                        continue;
                    }
                    ctx.actives.fetch_add(1, Ordering::SeqCst);
                    let (ctx2, locale, tls, port, c) = (
                        ctx.clone(),
                        e.locale.clone(),
                        e.tls.clone(),
                        e.port,
                        e.contrainte,
                    );
                    let lance = thread::Builder::new()
                        .name("diagnostic-connexion".into())
                        .spawn(move || {
                            traiter_connexion(flux, pair, &locale, port, c, tls, &ctx2);
                            ctx2.actives.fetch_sub(1, Ordering::SeqCst);
                        });
                    if lance.is_err() {
                        ctx.actives.fetch_sub(1, Ordering::SeqCst);
                    }
                }
                Err(err) if err.kind() == io::ErrorKind::WouldBlock => {}
                Err(_) => {}
            }
        }
        if !activite {
            thread::sleep(Duration::from_millis(50));
        }
    }
    // Les écouteurs sont libérés ici : plus aucun port ouvert.
}

fn traiter_connexion(
    flux: TcpStream,
    pair: SocketAddr,
    locale: &AdresseLocale,
    port: u16,
    contrainte: Contrainte,
    tls: Arc<ServerConfig>,
    ctx: &Contexte,
) {
    let famille = reseau::famille(&pair.ip());
    if !reseau::source_autorisee(locale, &pair) {
        ctx.emettre(Evenement::SourceRefusee { port, famille });
        return;
    }
    let echeance = Instant::now() + DELAI_CONNEXION;
    let Ok(mut flux) = FluxBorne::nouveau(flux, echeance, Some(ctx.arret.clone())) else {
        return;
    };
    let Ok(mut conn) = ServerConnection::new(tls) else {
        return;
    };
    let debut = Instant::now();
    while conn.is_handshaking() {
        match conn.complete_io(&mut flux) {
            Ok((0, 0)) => {
                ctx.emettre(Evenement::PoigneeEchouee {
                    port,
                    famille,
                    refus_certificat: false,
                    raison: "connexion fermée par le téléphone".into(),
                });
                return;
            }
            Ok(_) => {}
            Err(e) => {
                ctx.emettre(Evenement::PoigneeEchouee {
                    port,
                    famille,
                    refus_certificat: est_refus_certificat(&e),
                    raison: e.to_string(),
                });
                return;
            }
        }
    }
    ctx.emettre(Evenement::PoigneeReussie {
        port,
        famille,
        duree_ms: debut.elapsed().as_millis(),
    });
    let mut tls_flux = StreamOwned::new(conn, flux);
    let Ok(req) = http::lire_requete(&mut tls_flux) else {
        let _ = Reponse::vide(400).ecrire(&mut tls_flux, false);
        return;
    };
    let (rep, route) = repondre(ctx, contrainte, port, &pair, &req);
    ctx.emettre(Evenement::Requete {
        port,
        famille,
        route,
        statut: rep.statut,
    });
    let _ = rep.ecrire(&mut tls_flux, req.methode == "HEAD");
    tls_flux.conn.send_close_notify();
    let _ = tls_flux.flush();
}

fn est_code_resultat(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= LONGUEUR_MAX_RESULTAT
        && s.starts_with("PCR-P1")
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || " .=_:;/+-()".contains(c))
}

fn securiser(rep: Reponse, csp: &str, cache: &'static str) -> Reponse {
    rep.avec("Content-Security-Policy", csp)
        .avec("X-Content-Type-Options", "nosniff")
        .avec("Referrer-Policy", "no-referrer")
        .avec("Cache-Control", cache)
}

/// Partie hôte d'un en-tête `Host` (`nom:port`, `[v6]:port` ou sans port).
fn hote_sans_port(h: &str) -> &str {
    if let Some(reste) = h.strip_prefix('[') {
        return reste.split(']').next().unwrap_or("");
    }
    h.rsplit_once(':').map(|(a, _)| a).unwrap_or(h)
}

/// Réponse à une requête déjà lue (sans TLS : testable directement).
fn repondre(
    ctx: &Contexte,
    contrainte: Contrainte,
    port: u16,
    pair: &SocketAddr,
    req: &Requete,
) -> (Reponse, &'static str) {
    let no_store = "no-store";
    if !http::hote_autorise(req.hote.as_deref(), &ctx.hotes, port) {
        ctx.emettre(Evenement::HoteRefuse { port });
        return (
            securiser(Reponse::vide(421), &ctx.csp, no_store),
            "hote-refuse",
        );
    }
    let lecture = req.methode == "GET" || req.methode == "HEAD";
    let chemin = req.chemin.as_str();

    if contrainte != Contrainte::Aucune {
        let rep = match (lecture, chemin) {
            (true, "/diag/ping") => Reponse::vide(204),
            (true, "/") => Reponse::nouvelle(
                200,
                "text/plain; charset=utf-8",
                format!(
                    "Connexion sécurisée réussie sur le port {port} ({}).",
                    contrainte.libelle()
                ),
            ),
            (false, "/" | "/diag/ping") => Reponse::vide(405).avec("Allow", "GET, HEAD"),
            _ => Reponse::vide(404),
        };
        return (securiser(rep, &ctx.csp, no_store), "sonde");
    }

    if let Some((type_contenu, contenu, route)) = web::fichier(chemin) {
        let rep = if lecture {
            Reponse::nouvelle(200, type_contenu, contenu.to_vec())
        } else {
            Reponse::vide(405).avec("Allow", "GET, HEAD")
        };
        return (securiser(rep, &ctx.csp, "no-cache"), route);
    }

    let (rep, route) = match chemin {
        "/diag/ping" if lecture => (Reponse::vide(204), "ping"),
        "/diag/config.json" if lecture => (
            Reponse::nouvelle(200, "application/json", ctx.config_json.clone()),
            "config",
        ),
        "/diag/ping" | "/diag/config.json" => (
            Reponse::vide(405).avec("Allow", "GET, HEAD"),
            "methode-refusee",
        ),
        "/diag/connexion" | "/diag/resultat" if req.methode != "POST" => {
            (Reponse::vide(405).avec("Allow", "POST"), "methode-refusee")
        }
        "/diag/connexion" | "/diag/resultat"
            if !http::origine_autorisee(req.origine.as_deref(), req.hote.as_deref()) =>
        {
            ctx.emettre(Evenement::OrigineRefusee { port });
            (Reponse::vide(403), "origine-refusee")
        }
        "/diag/connexion" => {
            let par_ip = req
                .hote
                .as_deref()
                .map(|h| hote_sans_port(h).to_ascii_lowercase() != ctx.hotes[0])
                .unwrap_or(false);
            let json = format!(
                "{{\"famille\":\"{}\",\"hote\":\"{}\"}}",
                reseau::famille(&pair.ip()),
                if par_ip { "ip" } else { "local" }
            );
            (
                Reponse::nouvelle(200, "application/json", json),
                "connexion",
            )
        }
        "/diag/resultat" => match std::str::from_utf8(&req.corps).map(str::trim) {
            Ok(code) if est_code_resultat(code) => {
                if let Ok(mut r) = ctx.resultats.lock() {
                    if r.len() >= RESULTATS_MAX {
                        r.remove(0);
                    }
                    r.push(code.to_string());
                }
                ctx.emettre(Evenement::ResultatRecu {
                    code: code.to_string(),
                    famille: reseau::famille(&pair.ip()),
                });
                (Reponse::vide(204), "resultat")
            }
            _ => (Reponse::vide(400), "resultat-refuse"),
        },
        _ => (Reponse::vide(404), "inconnue"),
    };
    (securiser(rep, &ctx.csp, no_store), route)
}

// ── Profil par le partage de connexion de l'iPhone (décision 12) ────────────────────────────

/// Serveur HTTP en clair qui sert le profil UNE fois, seulement sur une adresse du partage de
/// connexion de l'iPhone, seulement à l'iPhone lui-même (passerelle `172.20.10.1`), au plus
/// `duree`.
pub struct ServeurProfil {
    arret: Arc<AtomicBool>,
    fil: Option<JoinHandle<()>>,
    pub port: u16,
}

impl ServeurProfil {
    /// Refuse toute adresse qui n'est pas dans la plage du partage de connexion de l'iPhone :
    /// le profil n'est jamais servi sur un réseau partagé (décision 12 du 07/12/2026).
    pub fn demarrer(
        adresse: &AdresseLocale,
        contenu: Arc<Vec<u8>>,
        duree: Duration,
        evenements: Sender<Evenement>,
    ) -> io::Result<ServeurProfil> {
        let ok = matches!(adresse.ip, IpAddr::V4(v4) if reseau::est_partage_connexion_iphone(v4));
        if !ok {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "le Mac n'est pas connecté au partage de connexion d'un iPhone",
            ));
        }
        let iphone = IpAddr::V4(reseau::PASSERELLE_PARTAGE_CONNEXION);
        Self::lancer(
            adresse,
            PORT_PROFIL,
            Some(iphone),
            contenu,
            duree,
            evenements,
        )
    }

    fn lancer(
        adresse: &AdresseLocale,
        port: u16,
        source_attendue: Option<IpAddr>,
        contenu: Arc<Vec<u8>>,
        duree: Duration,
        evenements: Sender<Evenement>,
    ) -> io::Result<ServeurProfil> {
        let ecouteur = TcpListener::bind(adresse_socket(adresse, port))?;
        ecouteur.set_nonblocking(true)?;
        let port = ecouteur.local_addr()?.port();
        let arret = Arc::new(AtomicBool::new(false));
        let locale = adresse.clone();
        let a2 = arret.clone();
        let fil = thread::Builder::new()
            .name("diagnostic-profil".into())
            .spawn(move || {
                let fin = Instant::now() + duree;
                let hotes = vec![locale.ip.to_string()];
                loop {
                    if a2.load(Ordering::SeqCst) {
                        let _ = evenements.send(Evenement::ProfilArrete("arrêt demandé"));
                        return;
                    }
                    if Instant::now() >= fin {
                        let _ = evenements.send(Evenement::ProfilArrete("délai écoulé"));
                        return;
                    }
                    let (flux, pair) = match ecouteur.accept() {
                        Ok(x) => x,
                        Err(_) => {
                            thread::sleep(Duration::from_millis(50));
                            continue;
                        }
                    };
                    if !reseau::source_autorisee(&locale, &pair) {
                        let _ = evenements.send(Evenement::SourceRefusee {
                            port,
                            famille: reseau::famille(&pair.ip()),
                        });
                        continue;
                    }
                    // Un autre appareil que l'iPhone du partage : rien n'est servi, le Mac
                    // prévient (un intrus pourrait aussi tenter de remplacer le profil).
                    if source_attendue.is_some_and(|s| reseau::ip_canonique(pair.ip()) != s) {
                        let _ = evenements.send(Evenement::ProfilRefuse);
                        continue;
                    }
                    // Échéance totale bornée par la fin du service : un client lent ne peut
                    // ni le prolonger au-delà de `duree`, ni retarder l'arrêt demandé.
                    let echeance = (Instant::now() + DELAI_CONNEXION).min(fin);
                    let Ok(mut flux) = FluxBorne::nouveau(flux, echeance, Some(a2.clone())) else {
                        continue;
                    };
                    let Ok(req) = http::lire_requete(&mut flux) else {
                        continue;
                    };
                    let servi = http::hote_autorise(req.hote.as_deref(), &hotes, port)
                        && req.methode == "GET"
                        && req.chemin == "/profil.mobileconfig";
                    let rep = if servi {
                        Reponse::nouvelle(200, crate::profil::TYPE_MIME, contenu.to_vec())
                    } else {
                        Reponse::vide(404)
                    }
                    .avec("Cache-Control", "no-store")
                    .avec("X-Content-Type-Options", "nosniff");
                    let ecrit = rep.ecrire(&mut flux, false).is_ok();
                    if servi && ecrit {
                        let _ = evenements.send(Evenement::ProfilTelecharge);
                        let _ = evenements.send(Evenement::ProfilArrete("profil envoyé une fois"));
                        return;
                    }
                }
            })?;
        Ok(ServeurProfil {
            arret,
            fil: Some(fil),
            port,
        })
    }

    pub fn actif(&self) -> bool {
        self.fil.as_ref().map(|f| !f.is_finished()).unwrap_or(false)
    }

    pub fn arreter(&mut self) {
        self.arret.store(true, Ordering::SeqCst);
        if let Some(f) = self.fil.take() {
            let _ = f.join();
        }
    }
}

impl Drop for ServeurProfil {
    fn drop(&mut self) {
        self.arreter();
    }
}

#[cfg(test)]
mod tests;
