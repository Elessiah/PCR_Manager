//! Fichiers de la page de diagnostic, embarqués dans le binaire (aucune ressource distante).

const INDEX: &str = include_str!("../web/index.html");
const DIAG_JS: &str = include_str!("../web/diag.js");
const DIAG_LIB_JS: &str = include_str!("../web/diag-lib.js");
const DIAG_CSS: &str = include_str!("../web/diag.css");
const SW_JS: &str = include_str!("../web/sw.js");
const MANIFESTE: &str = include_str!("../web/manifest.webmanifest");
const ICONE: &[u8] = include_bytes!("../../../src-tauri/icons/128x128.png");

/// (type de contenu, contenu, nom de route) du fichier statique demandé.
pub fn fichier(chemin: &str) -> Option<(&'static str, &'static [u8], &'static str)> {
    Some(match chemin {
        "/" | "/index.html" => ("text/html; charset=utf-8", INDEX.as_bytes(), "page"),
        "/diag.js" => (
            "text/javascript; charset=utf-8",
            DIAG_JS.as_bytes(),
            "script",
        ),
        "/diag-lib.js" => (
            "text/javascript; charset=utf-8",
            DIAG_LIB_JS.as_bytes(),
            "script",
        ),
        "/diag.css" => ("text/css; charset=utf-8", DIAG_CSS.as_bytes(), "style"),
        "/sw.js" => (
            "text/javascript; charset=utf-8",
            SW_JS.as_bytes(),
            "service-worker",
        ),
        "/manifest.webmanifest" => (
            "application/manifest+json",
            MANIFESTE.as_bytes(),
            "manifeste",
        ),
        "/icone.png" => ("image/png", ICONE, "icone"),
        _ => return None,
    })
}

/// Tous les fichiers texte (pour les tests).
pub const TEXTES: [(&str, &str); 6] = [
    ("index.html", INDEX),
    ("diag.js", DIAG_JS),
    ("diag-lib.js", DIAG_LIB_JS),
    ("diag.css", DIAG_CSS),
    ("sw.js", SW_JS),
    ("manifest.webmanifest", MANIFESTE),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aucune_ressource_distante_ni_script_en_ligne() {
        for (nom, contenu) in TEXTES {
            for motif in [
                "http://",
                "//cdn",
                "googleapis",
                "unpkg",
                "jsdelivr",
                "eval(",
                "new Function",
            ] {
                assert!(!contenu.contains(motif), "{nom} contient {motif}");
            }
            // Seules URL absolues permises : celles construites vers le Mac lui-même.
            for (i, _) in contenu.match_indices("https://") {
                let suite = &contenu[i..(i + 12).min(contenu.len())];
                assert_eq!(suite, "https://' + ", "{nom} : URL absolue codée en dur");
            }
        }
        assert!(!INDEX.contains("<script>"), "pas de script en ligne");
        assert!(!INDEX.contains(" on"), "pas d'attribut on…");
        assert!(!INDEX.contains("style="), "pas de style en ligne");
    }

    #[test]
    fn aucun_stockage_hors_cle_de_test() {
        for (nom, contenu) in TEXTES {
            assert!(!contenu.contains("localStorage"), "{nom}");
            assert!(!contenu.contains("sessionStorage"), "{nom}");
            assert!(!contenu.contains("document.cookie"), "{nom}");
            assert!(!contenu.contains("clipboard"), "{nom}");
        }
        // Le service worker ne met jamais en cache /diag/*.
        assert!(!SW_JS.contains("'/diag/"));
    }

    #[test]
    fn routes_statiques() {
        assert_eq!(fichier("/").unwrap().0, "text/html; charset=utf-8");
        assert_eq!(fichier("/index.html").unwrap().2, "page");
        assert_eq!(
            fichier("/icone.png").unwrap().1[..4],
            [0x89, b'P', b'N', b'G']
        );
        assert!(fichier("/../Cargo.toml").is_none());
        assert!(fichier("/diag/config.json").is_none());
        // Chaque fichier de la coquille du service worker existe.
        for chemin in [
            "/",
            "/diag.js",
            "/diag-lib.js",
            "/diag.css",
            "/manifest.webmanifest",
            "/icone.png",
        ] {
            assert!(fichier(chemin).is_some(), "{chemin}");
            assert!(
                SW_JS.contains(&format!("'{chemin}'")),
                "{chemin} dans la coquille"
            );
        }
    }
}
