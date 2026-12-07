//! Profil de configuration iOS (`.mobileconfig`) contenant UNIQUEMENT les certificats publics des
//! autorités du diagnostic, et son écriture dans un dossier privé (`docs/saisie-telephone.md`
//! § 5.1, point 5).

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use base64::Engine;

/// Préfixe des dossiers temporaires du diagnostic (nettoyés au lancement suivant).
pub const PREFIXE_DOSSIER: &str = "pcr-diagnostic-telephone-";
pub const NOM_FICHIER: &str = "PCR-Manager-diagnostic.mobileconfig";
pub const TYPE_MIME: &str = "application/x-apple-aspen-config";
/// iOS supprime de lui-même le profil (et la confiance dans ses autorités) au bout de 24 h
/// (clé de premier niveau `DurationUntilRemoval`) : un oubli de l'étape « Fin du test » ne
/// laisse pas d'autorité de test approuvée. Chaque lancement crée de nouvelles autorités : un
/// profil ne sert de toute façon qu'à un seul lancement.
pub const DUREE_AVANT_SUPPRESSION_S: u32 = 24 * 60 * 60;

fn echapper_xml(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn uuid() -> String {
    uuid::Uuid::new_v4().to_string().to_uppercase()
}

/// Construit le profil : une charge utile `com.apple.security.root` par autorité.
pub fn mobileconfig(nom_hote: &str, autorites: &[(&str, &[u8])]) -> String {
    let b64 = base64::engine::general_purpose::STANDARD;
    let mut charges = String::new();
    for (i, (nom, der)) in autorites.iter().enumerate() {
        let u = uuid();
        charges.push_str(&format!(
            "\t\t<dict>\n\
             \t\t\t<key>PayloadCertificateFileName</key>\n\t\t\t<string>autorite-{n}.cer</string>\n\
             \t\t\t<key>PayloadContent</key>\n\t\t\t<data>{data}</data>\n\
             \t\t\t<key>PayloadDescription</key>\n\t\t\t<string>Autorité locale du diagnostic PCR Manager (aucune donnée).</string>\n\
             \t\t\t<key>PayloadDisplayName</key>\n\t\t\t<string>{nom}</string>\n\
             \t\t\t<key>PayloadIdentifier</key>\n\t\t\t<string>fr.pcr-manager.diagnostic.autorite.{u}</string>\n\
             \t\t\t<key>PayloadType</key>\n\t\t\t<string>com.apple.security.root</string>\n\
             \t\t\t<key>PayloadUUID</key>\n\t\t\t<string>{u}</string>\n\
             \t\t\t<key>PayloadVersion</key>\n\t\t\t<integer>1</integer>\n\
             \t\t</dict>\n",
            n = i + 1,
            data = b64.encode(der),
            nom = echapper_xml(nom),
        ));
    }
    let u = uuid();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
         <!DOCTYPE plist PUBLIC \"-//Apple//DTD PLIST 1.0//EN\" \"http://www.apple.com/DTDs/PropertyList-1.0.dtd\">\n\
         <plist version=\"1.0\">\n<dict>\n\
         \t<key>DurationUntilRemoval</key>\n\t<real>{DUREE_AVANT_SUPPRESSION_S}</real>\n\
         \t<key>PayloadContent</key>\n\t<array>\n{charges}\t</array>\n\
         \t<key>PayloadDescription</key>\n\t<string>Test de la saisie depuis le téléphone ({hote}). Contient seulement des certificats publics, aucune donnée. À supprimer après le test (supprimé automatiquement au bout de 24 h).</string>\n\
         \t<key>PayloadDisplayName</key>\n\t<string>PCR Manager — diagnostic saisie téléphone</string>\n\
         \t<key>PayloadIdentifier</key>\n\t<string>fr.pcr-manager.diagnostic.{u}</string>\n\
         \t<key>PayloadOrganization</key>\n\t<string>PCR Manager</string>\n\
         \t<key>PayloadRemovalDisallowed</key>\n\t<false/>\n\
         \t<key>PayloadType</key>\n\t<string>Configuration</string>\n\
         \t<key>PayloadUUID</key>\n\t<string>{u}</string>\n\
         \t<key>PayloadVersion</key>\n\t<integer>1</integer>\n\
         </dict>\n</plist>\n",
        hote = echapper_xml(nom_hote),
    )
}

/// Profil écrit sur disque ; le dossier est supprimé à la libération.
#[derive(Debug)]
pub struct ProfilEcrit {
    pub dossier: PathBuf,
    pub chemin: PathBuf,
}

impl Drop for ProfilEcrit {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dossier);
    }
}

/// Supprime les dossiers laissés par un lancement précédent interrompu (Ctrl-C, panne), à
/// condition qu'ils datent d'au moins `age_minimal` : le profil d'une autre instance encore en
/// marche (qui s'arrête seule au bout de 60 min) n'est jamais effacé.
pub fn nettoyer_anciens(racine: &Path, age_minimal: Duration, maintenant: SystemTime) -> usize {
    let Ok(entrees) = fs::read_dir(racine) else {
        return 0;
    };
    let mut n = 0;
    for e in entrees.flatten() {
        let nom = e.file_name();
        let est_dossier = e
            .file_type()
            .map(|t| t.is_dir() && !t.is_symlink())
            .unwrap_or(false);
        let assez_ancien = e
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| maintenant.duration_since(t).ok())
            .map(|age| age >= age_minimal)
            .unwrap_or(false);
        if est_dossier
            && assez_ancien
            && nom.to_string_lossy().starts_with(PREFIXE_DOSSIER)
            && fs::remove_dir_all(e.path()).is_ok()
        {
            n += 1;
        }
    }
    n
}

/// Écrit le profil dans un nouveau dossier privé (`0700`) de `racine` (sur macOS : `$TMPDIR`,
/// propre à l'utilisateur), fichier créé en exclusif (`0600`).
pub fn ecrire(racine: &Path, contenu: &str) -> std::io::Result<ProfilEcrit> {
    let suffixe: String = rand::random::<[u8; 8]>()
        .iter()
        .map(|o| format!("{o:02x}"))
        .collect();
    let dossier = racine.join(format!("{PREFIXE_DOSSIER}{suffixe}"));
    #[cfg_attr(not(unix), allow(unused_mut))]
    let mut db = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        db.mode(0o700);
    }
    db.create(&dossier)?;
    let profil = ProfilEcrit {
        chemin: dossier.join(NOM_FICHIER),
        dossier,
    };
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut f = options.open(&profil.chemin)?;
    f.write_all(contenu.as_bytes())?;
    f.sync_all()?;
    Ok(profil)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profil_ne_contient_que_les_certificats_publics() {
        let p = mobileconfig(
            "mac.local",
            &[("Autorité <1>", b"\x30\x82\x01"), ("A2", b"\x01\x02")],
        );
        assert!(p.starts_with("<?xml"));
        assert_eq!(
            p.matches("<string>com.apple.security.root</string>")
                .count(),
            2
        );
        assert!(p.contains("<data>MIIB</data>"));
        assert!(p.contains("<data>AQI=</data>"));
        assert!(p.contains("Autorité &lt;1&gt;"), "nom échappé");
        assert!(!p.contains("PRIVATE"));
        assert!(!p.contains("com.apple.security.pkcs12"));
        assert!(p.contains("<key>PayloadRemovalDisallowed</key>\n\t<false/>"));
        // Suppression automatique par iOS au bout de 24 h (clé de premier niveau du profil).
        assert!(p.contains("<key>DurationUntilRemoval</key>\n\t<real>86400</real>"));
        assert!(
            p.find("DurationUntilRemoval").unwrap() < p.find("<array>").unwrap(),
            "clé du profil, pas d'une charge utile"
        );
        // Identifiants uniques.
        let uuids: Vec<&str> = p
            .match_indices("<key>PayloadUUID</key>")
            .map(|(i, _)| &p[i + 40..i + 76])
            .collect();
        assert_eq!(uuids.len(), 3);
        assert!(uuids[0] != uuids[1] && uuids[1] != uuids[2]);
    }

    #[test]
    fn ecriture_privee_puis_suppression() {
        let racine = tempfile::tempdir().unwrap();
        let chemin;
        let dossier;
        {
            let p = ecrire(racine.path(), "contenu").unwrap();
            chemin = p.chemin.clone();
            dossier = p.dossier.clone();
            assert_eq!(fs::read_to_string(&chemin).unwrap(), "contenu");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(
                    fs::metadata(&dossier).unwrap().permissions().mode() & 0o777,
                    0o700
                );
                assert_eq!(
                    fs::metadata(&chemin).unwrap().permissions().mode() & 0o777,
                    0o600
                );
            }
        }
        assert!(!dossier.exists(), "dossier supprimé à la libération");
    }

    #[test]
    fn nettoyage_des_anciens_dossiers_seulement() {
        let racine = tempfile::tempdir().unwrap();
        fs::create_dir(racine.path().join(format!("{PREFIXE_DOSSIER}ancien"))).unwrap();
        fs::create_dir(racine.path().join("autre-dossier")).unwrap();
        fs::write(racine.path().join(format!("{PREFIXE_DOSSIER}fichier")), "x").unwrap();
        let heure = Duration::from_secs(3600);
        // Dossier récent (autre instance en marche) : conservé.
        assert_eq!(nettoyer_anciens(racine.path(), heure, SystemTime::now()), 0);
        assert!(
            racine
                .path()
                .join(format!("{PREFIXE_DOSSIER}ancien"))
                .exists()
        );
        // Deux heures plus tard : effacé.
        let plus_tard = SystemTime::now() + 2 * heure;
        assert_eq!(nettoyer_anciens(racine.path(), heure, plus_tard), 1);
        assert!(racine.path().join("autre-dossier").exists());
        assert!(
            racine
                .path()
                .join(format!("{PREFIXE_DOSSIER}fichier"))
                .exists()
        );
    }
}
