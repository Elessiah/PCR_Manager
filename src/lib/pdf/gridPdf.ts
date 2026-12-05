// Générateur de PDF « grille » réutilisable (évaluation des compétences, lot F ; fiches du
// lot H) : en-tête établissement (logo facultatif + 2 lignes), titre, blocs « libellé : valeur »,
// grille à cocher par sections, bloc de validations vide. Entièrement local (jsPDF, aucune
// ressource réseau) ; le résultat reste en mémoire et n'est enregistré que par la fenêtre
// d'enregistrement du backend (aucun fichier temporaire).

import { jsPDF } from 'jspdf';

export interface GridPdfLogo {
  mime: 'image/png' | 'image/jpeg';
  base64: string;
}

export interface GridPdfSection {
  titre: string;
  lignes: { libelle: string; /** Colonne cochée (index dans `colonnes`), ou null. */ coche: number | null }[];
}

export interface GridPdfInput {
  entete: { logo?: GridPdfLogo | null; ligne1: string; ligne2?: string | null };
  titre: string[];
  /** Bloc d'identification : titre et paires (libellé, valeur), 2 paires par ligne. */
  bloc: { titre: string; champs: [string, string][] };
  /** Blocs supplémentaires, même présentation (ex. détecteur et doses d'une VT interne). */
  blocsSuivants?: { titre: string; champs: [string, string][] }[];
  /** Ligne d'information sous le bloc (ex. date de l'évaluation), facultative. */
  legende: string;
  colonnes: string[];
  sections: GridPdfSection[];
  validations: { titre: string; signataires: string[] };
}

/** Les polices standard du PDF (Helvetica) n'encodent que le Latin-1 : les autres caractères
 *  sont remplacés par un équivalent lisible. */
export function latin1(texte: string): string {
  const remplacements: Record<string, string> = {
    '\u2014': '-', '\u2013': '-', '\u2018': "'", '\u2019': "'", '\u201C': '"', '\u201D': '"',
    '\u2026': '...', '\u0153': 'oe', '\u0152': 'OE', '\u202F': ' ', '\u2009': ' ', '\u2022': '-',
  };
  let out = '';
  for (const ch of texte.normalize('NFC')) {
    const code = ch.codePointAt(0) ?? 0;
    if (remplacements[ch] !== undefined) out += remplacements[ch];
    else if (code === 0x09 || code === 0x0a) out += ' ';
    else if (code < 0x20 || (code >= 0x7f && code < 0xa0)) continue;
    else if (code <= 0xff) out += ch;
    else out += '?';
  }
  return out;
}

const BLEU: [number, number, number] = [31, 78, 121];
const GRIS: [number, number, number] = [235, 235, 235];
const MARGE = 15;

/** Dimensions d'une image (PNG ou JPEG) lues par jsPDF ; null si illisible. */
function dimensionsImage(doc: jsPDF, logo: GridPdfLogo): { w: number; h: number } | null {
  try {
    const p = doc.getImageProperties(`data:${logo.mime};base64,${logo.base64}`);
    return p.width > 0 && p.height > 0 ? { w: p.width, h: p.height } : null;
  } catch {
    return null;
  }
}

/** Construit le PDF (A4 portrait) et renvoie ses octets. */
export function buildGridPdf(input: GridPdfInput): ArrayBuffer {
  const doc = new jsPDF({ unit: 'mm', format: 'a4', compress: true });
  doc.setProperties({ title: latin1(input.titre.join(' - ')), creator: 'PCR Manager' });
  const largeur = doc.internal.pageSize.getWidth();
  const hauteurPage = doc.internal.pageSize.getHeight();
  const utile = largeur - 2 * MARGE;
  let y = MARGE;

  // ── En-tête : logo (facultatif) et établissement ──
  const hEntete = 26;
  const logo = input.entete.logo ?? null;
  const dims = logo ? dimensionsImage(doc, logo) : null;
  let xTexte = MARGE;
  doc.setDrawColor(150);
  doc.rect(MARGE, y, utile, hEntete);
  if (logo && dims) {
    const boite = 40;
    const echelle = Math.min((boite - 4) / dims.w, (hEntete - 4) / dims.h);
    const w = dims.w * echelle;
    const h = dims.h * echelle;
    doc.addImage(`data:${logo.mime};base64,${logo.base64}`, logo.mime === 'image/png' ? 'PNG' : 'JPEG', MARGE + (boite - w) / 2, y + (hEntete - h) / 2, w, h);
    doc.line(MARGE + boite, y, MARGE + boite, y + hEntete);
    xTexte = MARGE + boite;
  }
  const centre = (xTexte + MARGE + utile) / 2;
  const largeurTexte = MARGE + utile - xTexte - 4;
  doc.setTextColor(0);
  doc.setFont('helvetica', 'bold');
  doc.setFontSize(14);
  doc.text(doc.splitTextToSize(latin1(input.entete.ligne1), largeurTexte).slice(0, 2), centre, y + 9, { align: 'center' });
  if (input.entete.ligne2) {
    doc.setFont('helvetica', 'normal');
    doc.setFontSize(9);
    doc.text(doc.splitTextToSize(latin1(input.entete.ligne2), largeurTexte).slice(0, 2), centre, y + 19, { align: 'center' });
  }
  y += hEntete + 4;

  // ── Titre ──
  doc.setFont('helvetica', 'bold');
  doc.setFontSize(13);
  input.titre.forEach((ligne) => {
    const lignes = doc.splitTextToSize(latin1(ligne), utile);
    doc.text(lignes, largeur / 2, y + 4, { align: 'center' });
    y += 6 * lignes.length;
  });
  y += 2;

  // ── Blocs d'identification ──
  const colLib = 35;
  const colVal = utile / 2 - colLib;
  const dessinerBloc = (bloc: { titre: string; champs: [string, string][] }) => {
    if (y + 14 > hauteurPage - MARGE) {
      doc.addPage();
      y = MARGE;
    }
    doc.setFillColor(...BLEU);
    doc.rect(MARGE, y, utile, 7, 'F');
    doc.setTextColor(255);
    doc.setFont('helvetica', 'bold');
    doc.setFontSize(10);
    doc.text(latin1(bloc.titre), largeur / 2, y + 4.8, { align: 'center' });
    y += 7;
    doc.setTextColor(0);
    for (let i = 0; i < bloc.champs.length; i += 2) {
      const paire = bloc.champs.slice(i, i + 2);
      // Valeurs longues : renvoi à la ligne (jamais coupées), la ligne grandit pour les deux cellules.
      doc.setFont('helvetica', 'normal');
      doc.setFontSize(9);
      const valeurs = paire.map(([, valeur]) => doc.splitTextToSize(latin1(valeur), colVal - 3) as string[]);
      const lignes = Math.max(1, ...valeurs.map(v => v.length));
      const hauteurLigne = Math.max(7, 3.4 + lignes * 3.8);
      if (y + hauteurLigne > hauteurPage - MARGE) {
        doc.addPage();
        y = MARGE;
      }
      paire.forEach(([libelle], k) => {
        const x = MARGE + k * (utile / 2);
        doc.setFillColor(...GRIS);
        doc.rect(x, y, colLib, hauteurLigne, 'FD');
        doc.rect(x + colLib, y, colVal, hauteurLigne);
        doc.setFont('helvetica', 'bold');
        doc.setFontSize(8.5);
        doc.text(doc.splitTextToSize(latin1(libelle), colLib - 2)[0] ?? '', x + colLib / 2, y + hauteurLigne / 2 + 0.9, { align: 'center' });
        doc.setFont('helvetica', 'normal');
        doc.setFontSize(9);
        valeurs[k]?.forEach((ligne, n) => doc.text(ligne, x + colLib + 2, y + 4.6 + n * 3.8));
      });
      y += hauteurLigne;
    }
    y += 3;
  };
  dessinerBloc(input.bloc);
  (input.blocsSuivants ?? []).forEach(dessinerBloc);
  if (input.legende) {
    doc.setFont('helvetica', 'bold');
    doc.setFontSize(10);
    doc.text(latin1(input.legende), largeur / 2, y + 4, { align: 'center' });
    y += 7;
  }

  // ── Grille ──
  const colCoche = 9;
  const colTexte = utile - colCoche * input.colonnes.length;
  const nouvellePageSiBesoin = (h: number) => {
    if (y + h > hauteurPage - MARGE) {
      doc.addPage();
      y = MARGE;
    }
  };
  const entete = () => {
    doc.setFillColor(...BLEU);
    doc.rect(MARGE, y, utile, 7, 'F');
    doc.setTextColor(255);
    doc.setFont('helvetica', 'bold');
    doc.setFontSize(9);
    doc.text(latin1('Cotation : ' + input.colonnes.join('   ')), MARGE + 2, y + 4.8);
    input.colonnes.forEach((c, k) => {
      const code = c.split(' ')[0] ?? c;
      doc.text(latin1(code), MARGE + colTexte + colCoche * k + colCoche / 2, y + 4.8, { align: 'center' });
    });
    doc.setTextColor(0);
    y += 7;
  };
  entete();
  input.sections.forEach((section) => {
    nouvellePageSiBesoin(7);
    doc.setFont('helvetica', 'bold');
    doc.setFontSize(9);
    doc.rect(MARGE, y, utile, 7);
    doc.text(latin1(section.titre), MARGE + 2, y + 4.8);
    y += 7;
    section.lignes.forEach((ligne) => {
      doc.setFont('helvetica', 'normal');
      doc.setFontSize(9);
      const lignes = doc.splitTextToSize(latin1('- ' + ligne.libelle), colTexte - 6);
      const h = Math.max(7, 4 * lignes.length + 3);
      nouvellePageSiBesoin(h);
      doc.rect(MARGE, y, colTexte, h);
      doc.text(lignes, MARGE + 4, y + 4.8);
      input.colonnes.forEach((_, k) => {
        const x = MARGE + colTexte + colCoche * k;
        doc.rect(x, y, colCoche, h);
        if (ligne.coche === k) {
          doc.setFont('helvetica', 'bold');
          doc.setFontSize(11);
          doc.text('X', x + colCoche / 2, y + h / 2 + 1.5, { align: 'center' });
        }
      });
      y += h;
    });
  });
  y += 4;

  // ── Validations (vides : date, nom, prénom, signature à la main) ──
  const hValidations = 38;
  nouvellePageSiBesoin(hValidations);
  doc.setFillColor(...BLEU);
  doc.rect(MARGE, y, utile, 7, 'F');
  doc.setTextColor(255);
  doc.setFont('helvetica', 'bold');
  doc.setFontSize(10);
  doc.text(latin1(input.validations.titre), largeur / 2, y + 4.8, { align: 'center' });
  doc.setTextColor(0);
  y += 7;
  const n = Math.max(1, input.validations.signataires.length);
  const l = utile / n;
  input.validations.signataires.forEach((s, k) => {
    doc.rect(MARGE + k * l, y, l, 7);
    doc.rect(MARGE + k * l, y + 7, l, hValidations - 14);
    doc.text(latin1(s), MARGE + k * l + l / 2, y + 4.8, { align: 'center' });
  });

  return doc.output('arraybuffer');
}

/** Octets → base64 (pour l'envoi au backend). */
export function versBase64(octets: ArrayBuffer): string {
  const bytes = new Uint8Array(octets);
  let bin = '';
  const pas = 0x8000;
  for (let i = 0; i < bytes.length; i += pas) {
    bin += String.fromCharCode(...bytes.subarray(i, i + pas));
  }
  return btoa(bin);
}
