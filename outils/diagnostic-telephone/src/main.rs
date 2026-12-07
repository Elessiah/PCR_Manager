//! `pcr-diagnostic-telephone` : preuve sur le réseau réel de la saisie depuis le téléphone
//! (lot P1). Aucune donnée : voir `docs/saisie-telephone-diagnostic.md` pour le pas-à-pas.

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};
use std::net::IpAddr;
use std::process::Command;
use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use pcr_diagnostic_telephone::certificats::{self, Contrainte, JeuCertificats};
use pcr_diagnostic_telephone::profil;
use pcr_diagnostic_telephone::reseau::{self, AdresseLocale};
use pcr_diagnostic_telephone::serveur::{
    Config, Evenement, PORT_PRINCIPAL, PORT_PROFIL, Serveur, ServeurProfil, port_de,
};

const VERSION_CODE: u32 = 3;
/// Arrêt automatique : les ports ne restent jamais ouverts sans surveillance.
const DUREE_MAX: Duration = Duration::from_secs(60 * 60);
const DUREE_PROFIL: Duration = Duration::from_secs(5 * 60);
/// Lignes affichées au plus par sorte d'incident répétable (appareil hors réseau, en-tête refusé,
/// trop de connexions) : un appareil du réseau ne peut pas noyer le Terminal (et cacher un code
/// reçu ou un refus du profil) ; les suivants restent comptés dans le code du Mac.
const AFFICHAGES_MAX_PAR_INCIDENT: u32 = 5;

fn commande(programme: &str, args: &[&str]) -> Option<String> {
    let sortie = Command::new(programme).args(args).output().ok()?;
    if !sortie.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&sortie.stdout).trim().to_string())
}

/// Lit « enabled » / « disabled » dans une sortie de `socketfilterfw`.
fn etat_active(sortie: Option<&str>) -> Option<bool> {
    let s = sortie?.to_ascii_lowercase();
    if s.contains("disabled") || s.contains("state = 0") {
        Some(false)
    } else if s.contains("enabled") || s.contains("state = 1") || s.contains("state = 2") {
        Some(true)
    } else {
        None
    }
}

fn bit(v: Option<bool>) -> &'static str {
    match v {
        Some(true) => "1",
        Some(false) => "0",
        None => "-",
    }
}

/// Poignées de main d'un port : réussies, certificat refusé par le téléphone, autres échecs
/// (fermeture, délai, préconnexion abandonnée).
#[derive(Default, Clone, Copy)]
struct Poignees {
    ok: u32,
    refus: u32,
    autre: u32,
}

#[derive(Default)]
struct Stats {
    poignees: BTreeMap<u16, Poignees>,
    duree_totale_ms: u128,
    sources_refusees: u32,
    hotes_refuses: u32,
    origines_refusees: u32,
    limites: u32,
    profil_hotspot: Option<bool>,
    profil_refus: u32,
}

/// Sorte d'incident répétable (affichage limité), ou `None` pour un événement toujours affiché.
fn incident(e: &Evenement) -> Option<usize> {
    match e {
        Evenement::SourceRefusee { .. } => Some(0),
        Evenement::HoteRefuse { .. } => Some(1),
        Evenement::OrigineRefusee { .. } => Some(2),
        Evenement::LimiteConnexions => Some(3),
        _ => None,
    }
}

/// Ligne à afficher pour `e`, en limitant les incidents répétables (`vus` : déjà affichés).
fn ligne_affichee(e: &Evenement, ports: [u16; 3], vus: &mut [u32; 4]) -> Option<String> {
    let texte = decrire(e, ports)?;
    let Some(i) = incident(e) else {
        return Some(texte);
    };
    vus[i] = vus[i].saturating_add(1);
    match vus[i] {
        n if n < AFFICHAGES_MAX_PAR_INCIDENT => Some(texte),
        n if n == AFFICHAGES_MAX_PAR_INCIDENT => Some(format!(
            "{texte}\n(les suivants de ce type ne sont plus affichés ; ils sont comptés dans le code du Mac)"
        )),
        _ => None,
    }
}

fn code_mac(
    macos: &str,
    adresses: &[AdresseLocale],
    gen_ms: u128,
    ports: [u16; 3],
    pare_feu: (Option<bool>, Option<bool>),
    s: &Stats,
) -> String {
    let v4 = adresses.iter().filter(|a| a.ip.is_ipv4()).count();
    let v6 = adresses.len() - v4;
    let hs = adresses
        .iter()
        .any(|a| matches!(a.ip, IpAddr::V4(i) if reseau::est_partage_connexion_iphone(i)));
    let reussies: u32 = s.poignees.values().map(|p| p.ok).sum();
    let tls = if reussies > 0 {
        (s.duree_totale_ms / u128::from(reussies)).to_string()
    } else {
        "-".into()
    };
    let p = |port: u16| {
        let n = s.poignees.get(&port).copied().unwrap_or_default();
        format!("{}/{}/{}", n.ok, n.refus, n.autre)
    };
    let macos: String = macos
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '.')
        .collect();
    format!(
        "MAC-P1 v{VERSION_CODE} macOS={} V4={v4} V6={v6} HS={} PF={} BA={} GEN={gen_ms} TLS={tls} P1={} P2={} P3={} SRC={} HOTE={} ORIG={} LIM={} HSP={} HSR={}",
        if macos.is_empty() { "-".into() } else { macos },
        u8::from(hs),
        bit(pare_feu.0),
        bit(pare_feu.1),
        p(ports[0]),
        p(ports[1]),
        p(ports[2]),
        s.sources_refusees,
        s.hotes_refuses,
        s.origines_refusees,
        s.limites,
        bit(s.profil_hotspot),
        s.profil_refus,
    )
}

fn afficher_empreintes(empreintes: &[(String, String)]) {
    println!(
        "
Empreintes SHA-256 des autorités (à comparer EN ENTIER sur l'iPhone) :"
    );
    for (nom, empreinte) in empreintes {
        println!("  {nom}");
        println!("    {empreinte}");
    }
}

fn afficher_menu() {
    println!("\nCommandes (tapez la lettre puis Entrée) :");
    println!("  f  afficher le profil dans le Finder (pour l'envoyer par AirDrop)");
    println!(
        "  h  servir le profil par le partage de connexion de l'iPhone (5 min, un seul envoi)"
    );
    println!("  e  réafficher les empreintes");
    println!("  r  réafficher les codes reçus et le code du Mac");
    println!("  q  arrêter le diagnostic et quitter (ferme les ports, efface le profil)");
}

fn decrire(e: &Evenement, ports: [u16; 3]) -> Option<String> {
    let nom_port = |p: u16| match ports.iter().position(|x| *x == p) {
        Some(0) => format!("{p} (autorité 1)"),
        Some(1) => format!("{p} (autorité 2, contrainte compatible)"),
        Some(2) => format!("{p} (autorité 3, contrainte incompatible)"),
        _ => p.to_string(),
    };
    Some(match e {
        Evenement::PoigneeReussie {
            port,
            famille,
            duree_ms,
        } => {
            format!(
                "Connexion sécurisée établie sur le port {} en {famille} ({duree_ms} ms)",
                nom_port(*port)
            )
        }
        Evenement::PoigneeEchouee {
            port,
            famille,
            refus_certificat: true,
            raison,
        } => {
            format!(
                "Certificat refusé par le téléphone sur le port {} en {famille} : {raison}",
                nom_port(*port)
            )
        }
        Evenement::PoigneeEchouee {
            port,
            famille,
            refus_certificat: false,
            raison,
        } => {
            format!(
                "Connexion interrompue sur le port {} en {famille} (pas un refus de certificat) : {raison}",
                nom_port(*port)
            )
        }
        Evenement::EcouteIgnoree { port, raison } => {
            format!(
                "Écoute IPv6 impossible sur le port {port} (le test continue en IPv4) : {raison}"
            )
        }
        Evenement::SourceRefusee { port, famille } => {
            format!(
                "Connexion ignorée sur le port {port} ({famille}) : appareil hors du réseau local"
            )
        }
        Evenement::HoteRefuse { port } => {
            format!("Requête refusée sur le port {port} : en-tête Host inattendu")
        }
        Evenement::OrigineRefusee { port } => {
            format!("Requête refusée sur le port {port} : en-tête Origin inattendu")
        }
        Evenement::ResultatRecu { code, famille } => format!(
            "\n>>> Code reçu ({famille}) — vérifiez que son ID est celui affiché sur l'iPhone :\n{code}\n"
        ),
        Evenement::LimiteConnexions => "Trop de connexions simultanées : connexion fermée".into(),
        Evenement::ProfilRefuse => "\n>>> ATTENTION : un AUTRE appareil que l'iPhone a demandé le profil (rien ne lui a été \
envoyé).\n    Un autre appareil est connecté au partage de connexion : n'installez aucun profil, tapez q,\n    \
changez le mot de passe du partage et recommencez avec « 1 connexion » sur l'iPhone.\n".into(),
        Evenement::ProfilTelecharge => "Profil envoyé par le partage de connexion.".into(),
        Evenement::ProfilArrete(raison) => format!("Service du profil arrêté ({raison})."),
        Evenement::Requete { .. } => return None,
    })
}

fn noter(e: &Evenement, s: &mut Stats) {
    match e {
        Evenement::PoigneeReussie { port, duree_ms, .. } => {
            s.poignees.entry(*port).or_default().ok += 1;
            s.duree_totale_ms += duree_ms;
        }
        Evenement::PoigneeEchouee {
            port,
            refus_certificat,
            ..
        } => {
            let p = s.poignees.entry(*port).or_default();
            if *refus_certificat {
                p.refus += 1;
            } else {
                p.autre += 1;
            }
        }
        Evenement::SourceRefusee { .. } => s.sources_refusees += 1,
        Evenement::HoteRefuse { .. } => s.hotes_refuses += 1,
        Evenement::OrigineRefusee { .. } => s.origines_refusees += 1,
        Evenement::LimiteConnexions => s.limites += 1,
        Evenement::ProfilRefuse => s.profil_refus += 1,
        Evenement::ProfilTelecharge => s.profil_hotspot = Some(true),
        Evenement::ProfilArrete(_) if s.profil_hotspot.is_none() => s.profil_hotspot = Some(false),
        _ => {}
    }
}

fn lire_lignes() -> Receiver<String> {
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        for ligne in io::stdin().lock().lines() {
            let Ok(l) = ligne else { break };
            if tx.send(l.trim().to_lowercase()).is_err() {
                break;
            }
        }
    });
    rx
}

fn quitter_erreur(message: &str) -> ! {
    eprintln!("\nErreur : {message}");
    std::process::exit(1);
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args
        .iter()
        .any(|a| a == "--aide" || a == "-h" || a == "--help")
    {
        println!("Usage : pcr-diagnostic-telephone [--nom <nom-local-du-mac>]");
        println!("Voir docs/saisie-telephone-diagnostic.md (guide pas à pas).");
        return;
    }
    let nom_force = args
        .iter()
        .position(|a| a == "--nom")
        .and_then(|i| args.get(i + 1).cloned());

    println!("PCR Manager — diagnostic de la saisie depuis le téléphone (lot P1)");
    println!(
        "Aucune donnée n'est lue ni envoyée : ce programme n'ouvre ni la base, ni le Trousseau."
    );
    println!("Il s'arrête tout seul au bout de 60 minutes.\n");

    let macos = commande("sw_vers", &["-productVersion"]).unwrap_or_default();
    println!(
        "macOS : {}",
        if macos.is_empty() { "inconnu" } else { &macos }
    );

    let nom_brut = nom_force
        .or_else(|| commande("scutil", &["--get", "LocalHostName"]))
        .unwrap_or_else(|| quitter_erreur("nom local du Mac introuvable (option --nom)"));
    let nom = certificats::normaliser_nom_local(&nom_brut).unwrap_or_else(|e| quitter_erreur(&e));
    let hote = format!("{nom}.local");
    println!("Nom local du Mac : {hote}");
    println!(
        "  Ce nom figure dans les certificats et dans le profil envoyé à l'iPhone. S'il contient"
    );
    println!(
        "  un prénom, quittez (q), changez-le dans Préférences Système › Partage › Modifier, puis relancez."
    );

    let adresses = reseau::adresses_locales()
        .unwrap_or_else(|_| quitter_erreur("lecture des interfaces réseau impossible"));
    println!("\nAdresses d'écoute (réseau local seulement) :");
    if adresses.is_empty() {
        quitter_erreur("aucune adresse de réseau local privée : connectez le Mac au Wi-Fi.");
    }
    for a in &adresses {
        let hs = matches!(a.ip, IpAddr::V4(i) if reseau::est_partage_connexion_iphone(i));
        println!(
            "  {} {} {}/{}{}",
            a.interface,
            a.famille(),
            a.ip,
            a.prefixe,
            if hs {
                "  (partage de connexion d'un iPhone)"
            } else {
                ""
            }
        );
    }

    let fw = "/usr/libexec/ApplicationFirewall/socketfilterfw";
    let pare_feu = (
        etat_active(commande(fw, &["--getglobalstate"]).as_deref()),
        etat_active(commande(fw, &["--getblockall"]).as_deref()),
    );
    println!(
        "\nPare-feu macOS : {} ; « Bloquer toutes les connexions entrantes » : {}",
        match pare_feu.0 {
            Some(true) => "activé",
            Some(false) => "désactivé",
            None => "inconnu",
        },
        match pare_feu.1 {
            Some(true) => "OUI (le test ne pourra pas marcher)",
            Some(false) => "non",
            None => "inconnu",
        },
    );

    let lignes = lire_lignes();
    println!(
        "\nAppuyez sur Entrée pour créer les autorités de test et ouvrir les ports (q pour quitter)."
    );
    if lignes.recv().map(|l| l == "q").unwrap_or(true) {
        return;
    }

    let racine = std::env::temp_dir();
    let anciens = profil::nettoyer_anciens(
        &racine,
        DUREE_MAX + Duration::from_secs(10 * 60),
        std::time::SystemTime::now(),
    );
    if anciens > 0 {
        println!("{anciens} ancien(s) profil(s) de diagnostic effacé(s).");
    }

    let ipv4: Vec<_> = adresses
        .iter()
        .filter_map(|a| match a.ip {
            IpAddr::V4(i) => Some(i),
            IpAddr::V6(_) => None,
        })
        .collect();
    let debut = Instant::now();
    let maintenant = time::OffsetDateTime::now_utc();
    let jeux: Vec<JeuCertificats> = Contrainte::TOUTES
        .iter()
        .map(|c| {
            certificats::generer(&nom, &ipv4, *c, maintenant).unwrap_or_else(|e| quitter_erreur(&e))
        })
        .collect();
    let gen_ms = debut.elapsed().as_millis();
    println!(
        "Autorités et certificats créés en {gen_ms} ms (clés des autorités abandonnées aussitôt)."
    );

    let autorites: Vec<(&str, &[u8])> = jeux
        .iter()
        .map(|j| (j.nom_autorite.as_str(), j.autorite_der.as_slice()))
        .collect();
    let contenu_profil = profil::mobileconfig(&hote, &autorites);
    let fichier_profil = profil::ecrire(&racine, &contenu_profil)
        .unwrap_or_else(|e| quitter_erreur(&format!("écriture du profil impossible : {e}")));
    let octets_profil = Arc::new(contenu_profil.into_bytes());
    let empreintes: Vec<(String, String)> = jeux
        .iter()
        .map(|j| {
            (
                j.nom_autorite.clone(),
                certificats::empreinte_sha256(&j.autorite_der),
            )
        })
        .collect();
    afficher_empreintes(&empreintes);

    let ports = [
        port_de(Contrainte::Aucune, PORT_PRINCIPAL),
        port_de(Contrainte::Compatible, PORT_PRINCIPAL),
        port_de(Contrainte::Incompatible, PORT_PRINCIPAL),
    ];
    let (tx, rx) = mpsc::channel();
    let mut serveur = match Serveur::demarrer(
        Config {
            nom_hote: hote.clone(),
            ipv4_certificat: ipv4.clone(),
            adresses: adresses.clone(),
            port_principal: PORT_PRINCIPAL,
            jeux,
        },
        tx.clone(),
    ) {
        Ok(s) => s,
        Err(e) => {
            // `process::exit` ne libère rien : effacer le profil avant de quitter.
            drop(fichier_profil);
            quitter_erreur(&format!(
                "ouverture des ports impossible (diagnostic déjà lancé ?) : {e}"
            ))
        }
    };

    println!("\nDiagnostic démarré. Sur l'iPhone, ouvrez dans Safari :");
    println!("  https://{hote}:{}", ports[0]);
    for ip in &ipv4 {
        println!(
            "  (par l'adresse IP, si le nom .local ne répond pas : https://{ip}:{})",
            ports[0]
        );
    }
    afficher_menu();

    let mut stats = Stats::default();
    let mut vus = [0u32; 4];
    let mut serveur_profil: Option<ServeurProfil> = None;
    let fin = Instant::now() + DUREE_MAX;
    loop {
        if Instant::now() >= fin {
            println!("\nDurée maximale atteinte : arrêt automatique.");
            break;
        }
        match rx.recv_timeout(Duration::from_millis(200)) {
            Ok(e) => {
                noter(&e, &mut stats);
                if let Some(t) = ligne_affichee(&e, ports, &mut vus) {
                    println!("{t}");
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        let Ok(cmd) = lignes.try_recv() else { continue };
        match cmd.as_str() {
            "q" => break,
            "f" => {
                let ok = Command::new("open")
                    .arg("-R")
                    .arg(&fichier_profil.chemin)
                    .status()
                    .map(|s| s.success());
                if ok.unwrap_or(false) {
                    println!(
                        "Profil affiché dans le Finder : clic droit › Partager › AirDrop › votre iPhone."
                    );
                } else {
                    println!(
                        "Ouverture du Finder impossible. Fichier : {}",
                        fichier_profil.chemin.display()
                    );
                }
            }
            "h" => {
                if serveur_profil.as_ref().map(|s| s.actif()).unwrap_or(false) {
                    println!("Le profil est déjà servi.");
                    continue;
                }
                let Some(a) = adresses.iter().find(
                    |a| matches!(a.ip, IpAddr::V4(i) if reseau::est_partage_connexion_iphone(i)),
                ) else {
                    println!(
                        "Refusé : le Mac n'est pas connecté au partage de connexion d'un iPhone (172.20.10.x)."
                    );
                    println!("Le profil n'est jamais servi sur un réseau partagé (décision 12).");
                    continue;
                };
                println!(
                    "Vérifiez d'abord sur l'iPhone : Réglages › Partage de connexion › « 1 connexion » (le Mac seul)."
                );
                if let IpAddr::V4(propre) = a.ip {
                    let arp = commande("/usr/sbin/arp", &["-an", "-i", &a.interface]);
                    match arp
                        .as_deref()
                        .map(|t| reseau::autres_appareils_partage(t, propre))
                    {
                        Some(0) => {}
                        Some(n) => println!(
                            "ATTENTION : {n} autre(s) appareil(s) vu(s) récemment sur le partage de connexion. \
Si l'iPhone n'indique pas « 1 connexion », tapez q."
                        ),
                        None => println!(
                            "(Liste des appareils du partage illisible : fiez-vous à « 1 connexion » sur l'iPhone.)"
                        ),
                    }
                }
                println!(
                    "Seul l'iPhone du partage (172.20.10.1) peut télécharger le profil ; tout autre appareil est refusé et signalé."
                );
                match ServeurProfil::demarrer(a, octets_profil.clone(), DUREE_PROFIL, tx.clone()) {
                    Ok(s) => {
                        println!(
                            "Sur l'iPhone, ouvrez dans Safari : http://{}:{PORT_PROFIL}/profil.mobileconfig",
                            a.ip
                        );
                        println!(
                            "Puis comparez l'empreinte EN ENTIER (commande e) avant d'activer la confiance."
                        );
                        serveur_profil = Some(s);
                    }
                    Err(e) => println!("Service du profil impossible : {e}"),
                }
            }
            "e" => afficher_empreintes(&empreintes),
            "r" => {
                println!(
                    "\nCodes reçus du téléphone (à vérifier : même ID que sur l'écran de l'iPhone) :"
                );
                for c in serveur.resultats() {
                    println!("  {c}");
                }
                println!(
                    "Code du Mac :\n  {}",
                    code_mac(&macos, &adresses, gen_ms, ports, pare_feu, &stats)
                );
            }
            "" => {}
            _ => afficher_menu(),
        }
    }

    if let Some(mut s) = serveur_profil.take() {
        s.arreter();
    }
    serveur.arreter();
    for e in rx.try_iter() {
        noter(&e, &mut stats);
    }
    let resultats = serveur.resultats();
    drop(fichier_profil); // efface le dossier du profil
    println!("\nPorts fermés, profil effacé du Mac.");
    println!("\nÀ recopier dans le guide (docs/saisie-telephone-diagnostic.md) :");
    println!(
        "Code du Mac :\n  {}",
        code_mac(&macos, &adresses, gen_ms, ports, pare_feu, &stats)
    );
    if resultats.is_empty() {
        println!("Aucun code reçu du téléphone (recopiez celui affiché sur l'iPhone).");
    } else {
        println!(
            "Codes reçus du téléphone (recopiez de préférence ceux affichés sur l'iPhone ; vérifiez l'ID) :"
        );
        for c in resultats {
            println!("  {c}");
        }
    }
    let _ = io::stdout().flush();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lecture_du_pare_feu() {
        assert_eq!(
            etat_active(Some("Firewall is enabled. (State = 1)")),
            Some(true)
        );
        assert_eq!(
            etat_active(Some("Firewall is disabled. (State = 0)")),
            Some(false)
        );
        assert_eq!(
            etat_active(Some("Firewall has block all state set to disabled.")),
            Some(false)
        );
        assert_eq!(
            etat_active(Some("Block all INCOMING connections is enabled")),
            Some(true)
        );
        assert_eq!(etat_active(Some("???")), None);
        assert_eq!(etat_active(None), None);
    }

    #[test]
    fn code_du_mac() {
        let a = vec![
            AdresseLocale {
                interface: "en0".into(),
                ip: "172.20.10.2".parse().unwrap(),
                prefixe: 28,
                index: 4,
            },
            AdresseLocale {
                interface: "en0".into(),
                ip: "fe80::1".parse().unwrap(),
                prefixe: 64,
                index: 4,
            },
        ];
        let mut s = Stats::default();
        for e in [
            Evenement::PoigneeReussie {
                port: 47820,
                famille: "IPv4",
                duree_ms: 30,
            },
            Evenement::PoigneeReussie {
                port: 47820,
                famille: "IPv6",
                duree_ms: 10,
            },
            Evenement::PoigneeEchouee {
                port: 47822,
                famille: "IPv4",
                refus_certificat: true,
                raison: "x".into(),
            },
            Evenement::PoigneeEchouee {
                port: 47822,
                famille: "IPv4",
                refus_certificat: false,
                raison: "fermée".into(),
            },
            Evenement::SourceRefusee {
                port: 47820,
                famille: "IPv4",
            },
            Evenement::ProfilTelecharge,
        ] {
            noter(&e, &mut s);
        }
        let c = code_mac(
            "10.15.7\n",
            &a,
            900,
            [47820, 47821, 47822],
            (Some(true), Some(false)),
            &s,
        );
        assert_eq!(
            c,
            "MAC-P1 v3 macOS=10.15.7 V4=1 V6=1 HS=1 PF=1 BA=0 GEN=900 TLS=20 P1=2/0/0 P2=0/0/0 P3=0/1/1 SRC=1 HOTE=0 ORIG=0 LIM=0 HSP=1 HSR=0"
        );
        noter(&Evenement::ProfilRefuse, &mut s);
        noter(&Evenement::LimiteConnexions, &mut s);
        let c = code_mac("10.15.7", &a, 900, [47820, 47821, 47822], (None, None), &s);
        assert!(c.contains(" LIM=1 ") && c.ends_with(" HSR=1"), "{c}");
    }

    #[test]
    fn incidents_repetes_affiches_avec_parcimonie() {
        let p = [47820, 47821, 47822];
        let mut vus = [0u32; 4];
        let source = Evenement::SourceRefusee {
            port: 47820,
            famille: "IPv4",
        };
        let affichees: Vec<String> = (0..50)
            .filter_map(|_| ligne_affichee(&source, p, &mut vus))
            .collect();
        assert_eq!(affichees.len() as u32, AFFICHAGES_MAX_PAR_INCIDENT);
        assert!(affichees.last().unwrap().contains("ne sont plus affichés"));
        let limites = (0..50)
            .filter(|_| ligne_affichee(&Evenement::LimiteConnexions, p, &mut vus).is_some())
            .count();
        assert_eq!(
            limites as u32, AFFICHAGES_MAX_PAR_INCIDENT,
            "compteur propre à chaque sorte"
        );
        // Les événements importants restent toujours affichés.
        for _ in 0..50 {
            assert!(ligne_affichee(&Evenement::ProfilRefuse, p, &mut vus).is_some());
            assert!(
                ligne_affichee(
                    &Evenement::ResultatRecu {
                        code: "PCR-P1 v2 ID=ab12".into(),
                        famille: "IPv4",
                    },
                    p,
                    &mut vus
                )
                .is_some()
            );
        }
        let t = ligne_affichee(&Evenement::ProfilRefuse, p, &mut vus).unwrap();
        assert!(t.contains("AUTRE appareil") && t.contains("n'installez aucun profil"));
    }

    #[test]
    fn evenements_decrits_sans_adresse() {
        let p = [47820, 47821, 47822];
        let t = decrire(
            &Evenement::PoigneeEchouee {
                port: 47822,
                famille: "IPv4",
                refus_certificat: true,
                raison: "alerte".into(),
            },
            p,
        )
        .unwrap();
        assert!(t.contains("autorité 3") && t.contains("Certificat refusé"));
        let t = decrire(
            &Evenement::PoigneeEchouee {
                port: 47822,
                famille: "IPv4",
                refus_certificat: false,
                raison: "fermée".into(),
            },
            p,
        )
        .unwrap();
        assert!(t.contains("pas un refus de certificat"));
        let t = decrire(
            &Evenement::ResultatRecu {
                code: "PCR-P1 v2 ID=ab12".into(),
                famille: "IPv4",
            },
            p,
        )
        .unwrap();
        assert!(t.contains("IPv4") && t.contains("ID"));
        assert!(
            decrire(
                &Evenement::Requete {
                    port: 1,
                    famille: "IPv4",
                    route: "page",
                    statut: 200
                },
                p
            )
            .is_none()
        );
    }
}
