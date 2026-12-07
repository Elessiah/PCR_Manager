//! HTTP/1.1 minimal (une requête par connexion) et contrôles `Host` / `Origin`
//! (`docs/saisie-telephone.md` § 4.1).

use std::io::{Read, Write};

/// Taille maximale de l'en-tête d'une requête.
pub const TAILLE_MAX_ENTETE: usize = 8 * 1024;
/// Taille maximale du corps d'une requête (le diagnostic n'envoie qu'un code de résultat).
pub const TAILLE_MAX_CORPS: usize = 1024;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Requete {
    pub methode: String,
    /// Chemin sans la partie `?…`.
    pub chemin: String,
    pub hote: Option<String>,
    pub origine: Option<String>,
    pub corps: Vec<u8>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum ErreurHttp {
    /// Connexion fermée ou délai dépassé avant une requête complète.
    Interrompue,
    /// Requête mal formée.
    MalFormee,
    /// En-tête ou corps trop grand.
    TropGrande,
}

fn position_fin_entete(tampon: &[u8]) -> Option<usize> {
    tampon.windows(4).position(|w| w == b"\r\n\r\n")
}

/// Lit une requête complète (en-tête + corps de `Content-Length` octets).
pub fn lire_requete(flux: &mut impl Read) -> Result<Requete, ErreurHttp> {
    let mut tampon = Vec::with_capacity(1024);
    let mut bloc = [0u8; 1024];
    let fin = loop {
        if let Some(p) = position_fin_entete(&tampon) {
            break p;
        }
        if tampon.len() > TAILLE_MAX_ENTETE {
            return Err(ErreurHttp::TropGrande);
        }
        let n = flux.read(&mut bloc).map_err(|_| ErreurHttp::Interrompue)?;
        if n == 0 {
            return Err(ErreurHttp::Interrompue);
        }
        tampon.extend_from_slice(&bloc[..n]);
    };
    if fin > TAILLE_MAX_ENTETE {
        return Err(ErreurHttp::TropGrande);
    }
    let entete = std::str::from_utf8(&tampon[..fin]).map_err(|_| ErreurHttp::MalFormee)?;
    let mut lignes = entete.split("\r\n");
    let premiere = lignes.next().ok_or(ErreurHttp::MalFormee)?;
    let mut parties = premiere.split(' ');
    let methode = parties
        .next()
        .filter(|m| !m.is_empty())
        .ok_or(ErreurHttp::MalFormee)?;
    let cible = parties
        .next()
        .filter(|c| c.starts_with('/'))
        .ok_or(ErreurHttp::MalFormee)?;
    let version = parties.next().ok_or(ErreurHttp::MalFormee)?;
    if parties.next().is_some() || !version.starts_with("HTTP/1.") {
        return Err(ErreurHttp::MalFormee);
    }
    let mut hote = None;
    let mut origine = None;
    let mut longueur: usize = 0;
    let mut longueur_vue = false;
    for ligne in lignes {
        let (nom, valeur) = ligne.split_once(':').ok_or(ErreurHttp::MalFormee)?;
        let valeur = valeur.trim();
        match nom.trim().to_ascii_lowercase().as_str() {
            // Un en-tête de sécurité en double est refusé (ambiguïté).
            "host" if hote.is_some() => return Err(ErreurHttp::MalFormee),
            "host" => hote = Some(valeur.to_string()),
            "origin" if origine.is_some() => return Err(ErreurHttp::MalFormee),
            "origin" => origine = Some(valeur.to_string()),
            "content-length" if longueur_vue => return Err(ErreurHttp::MalFormee),
            "content-length" => {
                longueur_vue = true;
                longueur = valeur.parse().map_err(|_| ErreurHttp::MalFormee)?;
            }
            "transfer-encoding" => return Err(ErreurHttp::MalFormee),
            _ => {}
        }
    }
    if longueur > TAILLE_MAX_CORPS {
        return Err(ErreurHttp::TropGrande);
    }
    let mut corps = tampon[fin + 4..].to_vec();
    if corps.len() > longueur {
        return Err(ErreurHttp::MalFormee);
    }
    while corps.len() < longueur {
        let n = flux.read(&mut bloc).map_err(|_| ErreurHttp::Interrompue)?;
        if n == 0 {
            return Err(ErreurHttp::Interrompue);
        }
        corps.extend_from_slice(&bloc[..n]);
        if corps.len() > longueur {
            return Err(ErreurHttp::MalFormee);
        }
    }
    let chemin = cible.split(['?', '#']).next().unwrap_or("/").to_string();
    Ok(Requete {
        methode: methode.to_string(),
        chemin,
        hote,
        origine,
        corps,
    })
}

/// `Host` doit valoir exactement l'un des hôtes attendus suivi de `:port` (comparaison en
/// minuscules ASCII ; la liste vient du certificat, jamais de la requête).
pub fn hote_autorise(hote: Option<&str>, hotes: &[String], port: u16) -> bool {
    let Some(h) = hote else { return false };
    let h = h.to_ascii_lowercase();
    hotes
        .iter()
        .any(|attendu| h == format!("{}:{port}", attendu.to_ascii_lowercase()))
}

/// `Origin` doit être exactement `https://<Host>` de la même requête (déjà vérifié).
pub fn origine_autorisee(origine: Option<&str>, hote: Option<&str>) -> bool {
    match (origine, hote) {
        (Some(o), Some(h)) => {
            o.to_ascii_lowercase() == format!("https://{}", h.to_ascii_lowercase())
        }
        _ => false,
    }
}

pub struct Reponse {
    pub statut: u16,
    pub type_contenu: &'static str,
    pub corps: Vec<u8>,
    pub en_tetes: Vec<(&'static str, String)>,
}

impl Reponse {
    pub fn nouvelle(statut: u16, type_contenu: &'static str, corps: impl Into<Vec<u8>>) -> Self {
        Reponse {
            statut,
            type_contenu,
            corps: corps.into(),
            en_tetes: Vec::new(),
        }
    }

    pub fn vide(statut: u16) -> Self {
        Self::nouvelle(statut, "text/plain; charset=utf-8", Vec::new())
    }

    pub fn avec(mut self, nom: &'static str, valeur: impl Into<String>) -> Self {
        self.en_tetes.push((nom, valeur.into()));
        self
    }

    pub fn ecrire(&self, flux: &mut impl Write, methode_head: bool) -> std::io::Result<()> {
        let raison = match self.statut {
            200 => "OK",
            204 => "No Content",
            400 => "Bad Request",
            403 => "Forbidden",
            404 => "Not Found",
            405 => "Method Not Allowed",
            413 => "Content Too Large",
            421 => "Misdirected Request",
            _ => "Error",
        };
        let mut s = format!(
            "HTTP/1.1 {} {raison}\r\nContent-Type: {}\r\nContent-Length: {}\r\nConnection: close\r\n",
            self.statut,
            self.type_contenu,
            self.corps.len()
        );
        for (n, v) in &self.en_tetes {
            s.push_str(&format!("{n}: {v}\r\n"));
        }
        s.push_str("\r\n");
        flux.write_all(s.as_bytes())?;
        if !methode_head {
            flux.write_all(&self.corps)?;
        }
        flux.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn lire(s: &[u8]) -> Result<Requete, ErreurHttp> {
        lire_requete(&mut Cursor::new(s.to_vec()))
    }

    #[test]
    fn requete_get_simple() {
        let r = lire(b"GET /diag/ping?x=1 HTTP/1.1\r\nHost: mac.local:47820\r\n\r\n").unwrap();
        assert_eq!(r.methode, "GET");
        assert_eq!(r.chemin, "/diag/ping");
        assert_eq!(r.hote.as_deref(), Some("mac.local:47820"));
        assert!(r.origine.is_none());
        assert!(r.corps.is_empty());
    }

    #[test]
    fn requete_post_avec_corps() {
        let r = lire(
            b"POST /diag/resultat HTTP/1.1\r\nHost: h:1\r\nOrigin: https://h:1\r\nContent-Length: 5\r\n\r\nabcde",
        )
        .unwrap();
        assert_eq!(r.corps, b"abcde");
        assert_eq!(r.origine.as_deref(), Some("https://h:1"));
    }

    #[test]
    fn requetes_refusees() {
        assert_eq!(
            lire(b"GET / HTTP/1.1\r\nHost: a\r\n").unwrap_err(),
            ErreurHttp::Interrompue
        );
        assert_eq!(
            lire(b"GET x HTTP/1.1\r\n\r\n").unwrap_err(),
            ErreurHttp::MalFormee
        );
        assert_eq!(
            lire(b"GET / SMTP\r\n\r\n").unwrap_err(),
            ErreurHttp::MalFormee
        );
        assert_eq!(
            lire(b"GET / HTTP/1.1\r\nHost: a\r\nHost: b\r\n\r\n").unwrap_err(),
            ErreurHttp::MalFormee
        );
        assert_eq!(
            lire(b"POST / HTTP/1.1\r\nTransfer-Encoding: chunked\r\n\r\n").unwrap_err(),
            ErreurHttp::MalFormee
        );
        assert_eq!(
            lire(b"POST / HTTP/1.1\r\nContent-Length: 99999\r\n\r\n").unwrap_err(),
            ErreurHttp::TropGrande
        );
        assert_eq!(
            lire(b"POST / HTTP/1.1\r\nContent-Length: 2\r\n\r\nabc").unwrap_err(),
            ErreurHttp::MalFormee
        );
        let mut long = b"GET / HTTP/1.1\r\nX: ".to_vec();
        long.extend(vec![b'a'; TAILLE_MAX_ENTETE + 10]);
        assert_eq!(lire(&long).unwrap_err(), ErreurHttp::TropGrande);
    }

    #[test]
    fn controle_de_l_hote() {
        let hotes = vec!["mac.local".to_string(), "192.168.1.20".to_string()];
        assert!(hote_autorise(Some("mac.local:47820"), &hotes, 47820));
        assert!(hote_autorise(Some("MAC.Local:47820"), &hotes, 47820));
        assert!(hote_autorise(Some("192.168.1.20:47820"), &hotes, 47820));
        assert!(!hote_autorise(Some("mac.local:47821"), &hotes, 47820));
        assert!(!hote_autorise(Some("mac.local"), &hotes, 47820));
        assert!(!hote_autorise(Some("evil.example:47820"), &hotes, 47820));
        assert!(!hote_autorise(Some("mac.local.evil:47820"), &hotes, 47820));
        assert!(!hote_autorise(None, &hotes, 47820));
    }

    #[test]
    fn controle_de_l_origine() {
        assert!(origine_autorisee(
            Some("https://mac.local:47820"),
            Some("mac.local:47820")
        ));
        assert!(!origine_autorisee(
            Some("http://mac.local:47820"),
            Some("mac.local:47820")
        ));
        assert!(!origine_autorisee(
            Some("https://evil:47820"),
            Some("mac.local:47820")
        ));
        assert!(!origine_autorisee(Some("null"), Some("mac.local:47820")));
        assert!(!origine_autorisee(None, Some("mac.local:47820")));
    }

    #[test]
    fn ecriture_de_la_reponse() {
        let mut sortie = Vec::new();
        Reponse::nouvelle(200, "text/plain", "ok")
            .avec("X-Test", "1")
            .ecrire(&mut sortie, false)
            .unwrap();
        let s = String::from_utf8(sortie).unwrap();
        assert!(s.starts_with("HTTP/1.1 200 OK\r\n"));
        assert!(s.contains("Content-Length: 2\r\n"));
        assert!(s.contains("X-Test: 1\r\n"));
        assert!(s.ends_with("\r\n\r\nok"));
        let mut sortie = Vec::new();
        Reponse::nouvelle(200, "text/plain", "ok")
            .ecrire(&mut sortie, true)
            .unwrap();
        assert!(String::from_utf8(sortie).unwrap().ends_with("\r\n\r\n"));
    }
}
