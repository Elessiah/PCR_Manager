//! Écriture d'un classeur Excel (.xlsx) minimal (lot V) : modèle vide de l'import des
//! travailleurs, et fichiers de test synthétiques. Seulement la crate `zip` (déjà utilisée par
//! la lecture) : aucun texte n'est jamais interprété (tout est échappé), aucune formule.

use std::io::{Cursor, Write};

/// Styles des cellules (index dans `cellXfs` de `styles.xml`).
pub(crate) const STYLE_DATE: u32 = 1;
pub(crate) const STYLE_GRAS: u32 = 2;
pub(crate) const STYLE_TEXTE: u32 = 3;

/// Valeur d'une cellule écrite.
#[derive(Debug, Clone)]
pub(crate) enum CelluleXlsx {
    /// Texte en ligne (`inlineStr`), avec un style éventuel.
    Texte(String, u32),
    /// Texte partagé (`sharedStrings.xml`), comme l'enregistre Excel.
    #[cfg_attr(not(test), allow(dead_code))]
    Partage(String),
    /// Nombre (style 0 : nombre ; `STYLE_DATE` : date Excel).
    #[cfg_attr(not(test), allow(dead_code))]
    Nombre(f64, u32),
    /// Valeur brute d'un type donné (`t="b"`, `t="e"`…), pour les tests.
    #[cfg_attr(not(test), allow(dead_code))]
    Brute(&'static str, String),
}

/// Une feuille : nom, lignes (n° de ligne à partir de 1, cellules (n° de colonne à partir de 0,
/// valeur)), largeurs et styles de colonnes, fusions (`A1:G1`), lignes figées en haut.
#[derive(Debug, Clone, Default)]
pub(crate) struct FeuilleXlsx {
    pub nom: String,
    pub lignes: Vec<(u32, Vec<(u32, CelluleXlsx)>)>,
    /// (première colonne, dernière colonne (à partir de 1), largeur, style).
    pub colonnes: Vec<(u32, u32, f64, u32)>,
    pub fusions: Vec<String>,
    pub lignes_figees: u32,
}

/// Lettres d'une colonne (0 → A, 25 → Z, 26 → AA).
pub(crate) fn lettres_colonne(mut col: u32) -> String {
    let mut s = Vec::new();
    loop {
        s.push(b'A' + (col % 26) as u8);
        if col < 26 {
            break;
        }
        col = col / 26 - 1;
    }
    s.reverse();
    String::from_utf8(s).unwrap_or_default()
}

fn echapper(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c => out.push(c),
        }
    }
    out
}

const NS: &str = "http://schemas.openxmlformats.org/spreadsheetml/2006/main";
const NS_R: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const NS_REL: &str = "http://schemas.openxmlformats.org/package/2006/relationships";
const ENTETE_XML: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

const STYLES: &str = concat!(
    "<styleSheet xmlns=\"http://schemas.openxmlformats.org/spreadsheetml/2006/main\">",
    "<fonts count=\"2\"><font><sz val=\"11\"/><name val=\"Calibri\"/></font><font><b/><sz val=\"11\"/><name val=\"Calibri\"/></font></fonts>",
    "<fills count=\"2\"><fill><patternFill patternType=\"none\"/></fill><fill><patternFill patternType=\"gray125\"/></fill></fills>",
    "<borders count=\"1\"><border><left/><right/><top/><bottom/><diagonal/></border></borders>",
    "<cellStyleXfs count=\"1\"><xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\"/></cellStyleXfs>",
    "<cellXfs count=\"4\">",
    "<xf numFmtId=\"0\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\"/>",
    "<xf numFmtId=\"14\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\"/>",
    "<xf numFmtId=\"0\" fontId=\"1\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyFont=\"1\" applyAlignment=\"1\"><alignment wrapText=\"1\" vertical=\"center\"/></xf>",
    "<xf numFmtId=\"49\" fontId=\"0\" fillId=\"0\" borderId=\"0\" xfId=\"0\" applyNumberFormat=\"1\"/>",
    "</cellXfs>",
    "<cellStyles count=\"1\"><cellStyle name=\"Normal\" xfId=\"0\" builtinId=\"0\"/></cellStyles>",
    "</styleSheet>"
);

fn xml_feuille(f: &FeuilleXlsx, partages: &mut Vec<String>) -> String {
    let mut x = String::new();
    x.push_str(ENTETE_XML);
    x.push_str(&format!("<worksheet xmlns=\"{NS}\" xmlns:r=\"{NS_R}\">"));
    if f.lignes_figees > 0 {
        let haut = format!("A{}", f.lignes_figees + 1);
        x.push_str(&format!(
            "<sheetViews><sheetView workbookViewId=\"0\"><pane ySplit=\"{}\" topLeftCell=\"{haut}\" activePane=\"bottomLeft\" state=\"frozen\"/></sheetView></sheetViews>",
            f.lignes_figees
        ));
    }
    if !f.colonnes.is_empty() {
        x.push_str("<cols>");
        for (min, max, largeur, style) in &f.colonnes {
            x.push_str(&format!("<col min=\"{min}\" max=\"{max}\" width=\"{largeur}\" style=\"{style}\" customWidth=\"1\"/>"));
        }
        x.push_str("</cols>");
    }
    x.push_str("<sheetData>");
    for (num, cellules) in &f.lignes {
        x.push_str(&format!("<row r=\"{num}\">"));
        for (col, cellule) in cellules {
            let r = format!("{}{num}", lettres_colonne(*col));
            match cellule {
                CelluleXlsx::Texte(t, style) => x.push_str(&format!(
                    "<c r=\"{r}\" t=\"inlineStr\" s=\"{style}\"><is><t xml:space=\"preserve\">{}</t></is></c>",
                    echapper(t)
                )),
                CelluleXlsx::Partage(t) => {
                    let i = partages.iter().position(|p| p == t).unwrap_or_else(|| {
                        partages.push(t.clone());
                        partages.len() - 1
                    });
                    x.push_str(&format!("<c r=\"{r}\" t=\"s\"><v>{i}</v></c>"));
                }
                CelluleXlsx::Nombre(n, style) => x.push_str(&format!("<c r=\"{r}\" s=\"{style}\"><v>{n}</v></c>")),
                CelluleXlsx::Brute(t, v) => x.push_str(&format!("<c r=\"{r}\" t=\"{t}\"><v>{}</v></c>", echapper(v))),
            }
        }
        x.push_str("</row>");
    }
    x.push_str("</sheetData>");
    if !f.fusions.is_empty() {
        x.push_str(&format!("<mergeCells count=\"{}\">", f.fusions.len()));
        for m in &f.fusions {
            x.push_str(&format!("<mergeCell ref=\"{m}\"/>"));
        }
        x.push_str("</mergeCells>");
    }
    x.push_str("</worksheet>");
    x
}

/// Classeur .xlsx (octets) avec ces feuilles, dans l'ordre.
pub(crate) fn ecrire_classeur(feuilles: &[FeuilleXlsx]) -> Result<Vec<u8>, String> {
    let erreur = |_| "Impossible de préparer le fichier Excel.".to_string();
    let mut partages: Vec<String> = Vec::new();
    let xml_feuilles: Vec<String> = feuilles.iter().map(|f| xml_feuille(f, &mut partages)).collect();

    let mut types = format!(
        "{ENTETE_XML}<Types xmlns=\"http://schemas.openxmlformats.org/package/2006/content-types\">\
         <Default Extension=\"rels\" ContentType=\"application/vnd.openxmlformats-package.relationships+xml\"/>\
         <Default Extension=\"xml\" ContentType=\"application/xml\"/>\
         <Override PartName=\"/xl/workbook.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml\"/>\
         <Override PartName=\"/xl/styles.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml\"/>"
    );
    let mut classeur = format!("{ENTETE_XML}<workbook xmlns=\"{NS}\" xmlns:r=\"{NS_R}\"><sheets>");
    let mut liens = format!("{ENTETE_XML}<Relationships xmlns=\"{NS_REL}\">");
    for (i, f) in feuilles.iter().enumerate() {
        let n = i + 1;
        types.push_str(&format!(
            "<Override PartName=\"/xl/worksheets/sheet{n}.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml\"/>"
        ));
        classeur.push_str(&format!("<sheet name=\"{}\" sheetId=\"{n}\" r:id=\"rId{n}\"/>", echapper(&f.nom)));
        liens.push_str(&format!(
            "<Relationship Id=\"rId{n}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet\" Target=\"worksheets/sheet{n}.xml\"/>"
        ));
    }
    let n = feuilles.len();
    liens.push_str(&format!(
        "<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles\" Target=\"styles.xml\"/>",
        n + 1
    ));
    if !partages.is_empty() {
        types.push_str("<Override PartName=\"/xl/sharedStrings.xml\" ContentType=\"application/vnd.openxmlformats-officedocument.spreadsheetml.sharedStrings+xml\"/>");
        liens.push_str(&format!(
            "<Relationship Id=\"rId{}\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/sharedStrings\" Target=\"sharedStrings.xml\"/>",
            n + 2
        ));
    }
    types.push_str("</Types>");
    classeur.push_str("</sheets></workbook>");
    liens.push_str("</Relationships>");

    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
    let mut ajouter = |nom: &str, contenu: &str| -> Result<(), String> {
        zip.start_file(nom, options).map_err(erreur)?;
        zip.write_all(contenu.as_bytes()).map_err(|_| "Impossible de préparer le fichier Excel.".to_string())
    };
    ajouter("[Content_Types].xml", &types)?;
    ajouter(
        "_rels/.rels",
        &format!(
            "{ENTETE_XML}<Relationships xmlns=\"{NS_REL}\"><Relationship Id=\"rId1\" Type=\"http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument\" Target=\"xl/workbook.xml\"/></Relationships>"
        ),
    )?;
    ajouter("xl/workbook.xml", &classeur)?;
    ajouter("xl/_rels/workbook.xml.rels", &liens)?;
    ajouter("xl/styles.xml", &format!("{ENTETE_XML}{STYLES}"))?;
    for (i, x) in xml_feuilles.iter().enumerate() {
        ajouter(&format!("xl/worksheets/sheet{}.xml", i + 1), x)?;
    }
    if !partages.is_empty() {
        let mut s = format!("{ENTETE_XML}<sst xmlns=\"{NS}\" count=\"{0}\" uniqueCount=\"{0}\">", partages.len());
        for p in &partages {
            s.push_str(&format!("<si><t xml:space=\"preserve\">{}</t></si>", echapper(p)));
        }
        s.push_str("</sst>");
        ajouter("xl/sharedStrings.xml", &s)?;
    }
    let curseur = zip.finish().map_err(erreur)?;
    Ok(curseur.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lettres_des_colonnes() {
        assert_eq!(lettres_colonne(0), "A");
        assert_eq!(lettres_colonne(25), "Z");
        assert_eq!(lettres_colonne(26), "AA");
        assert_eq!(lettres_colonne(27), "AB");
        assert_eq!(lettres_colonne(51), "AZ");
        assert_eq!(lettres_colonne(52), "BA");
        assert_eq!(lettres_colonne(701), "ZZ");
        assert_eq!(lettres_colonne(702), "AAA");
    }

    #[test]
    fn texte_echappe() {
        assert_eq!(echapper("a<b>&\"c'"), "a&lt;b&gt;&amp;&quot;c&apos;");
    }
}
