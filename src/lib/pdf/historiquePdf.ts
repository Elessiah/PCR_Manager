// PDF de l'historique des contrôles (lot R), filtres appliqués. Exception confirmée par
// l'utilisateur (07/12/2026) à « jamais de donnée en clair hors de la base » : données
// d'appareils et de contrôles SEULEMENT (aucune donnée de santé, aucun identifiant de
// travailleur, aucun texte libre : observations, constats et commentaires restent dans la
// base) ; noms d'intervenant / organisme tels que saisis dans les contrôles. Construit en
// mémoire (jsPDF, aucune ressource réseau), enregistré seulement là où l'utilisateur le choisit.

import { jsPDF } from 'jspdf';
import type { Appareil } from '../../types/domain';
import { formatDateFr } from '../dates';
import { parAnnee, texteResultat, type EntreeHistorique, type SectionHistorique } from '../historique';
import { latin1 } from './gridPdf';

export type LignePdf = [date: string, controle: string, resultat: string, intervenants: string, rapport: string];

export interface HistoriquePdfInput {
  etablissement: string;
  titre: string;
  /** Lignes d'information sous le titre (filtres, date d'édition). */
  infos: string[];
  sections: Array<{
    titre: string;
    sousTitre: string;
    annees: Array<{ annee: string; lignes: LignePdf[] }>;
  }>;
}

export const COLONNES_PDF = ['Date', 'Contrôle', 'Résultat', 'Intervenant / organisme', 'Rapport PDF'] as const;

function identification(a: Pick<Appareil, 'marque' | 'modele' | 'numero_serie' | 'lieu_utilisation'>): string {
  const parts = [a.marque, a.modele, a.numero_serie ? `n° de série ${a.numero_serie}` : null, a.lieu_utilisation]
    .map(x => (x ?? '').trim())
    .filter(Boolean);
  return parts.join(' · ');
}

/** Rapport d'une entrée : « Joint », « Non joint », « Grille » ou « — » (non réalisé). */
export type EtatRapport = (e: EntreeHistorique) => string;

export function historiquePdfInput(
  etablissement: string | null | undefined,
  sections: SectionHistorique[],
  infos: string[],
  etatRapport: EtatRapport,
): HistoriquePdfInput {
  return {
    etablissement: (etablissement ?? '').trim() || 'Établissement',
    titre: 'Historique des contrôles des appareils',
    infos,
    sections: sections.map(s => ({
      titre: s.appareil.designation,
      sousTitre: identification(s.appareil),
      annees: parAnnee(s.entrees).map(g => ({
        annee: g.annee === null ? 'Date illisible' : String(g.annee),
        lignes: g.entrees.map((e): LignePdf => [
          e.date ? formatDateFr(e.date) : e.dateBrute || '—',
          e.libelle,
          [texteResultat(e.resultat), e.noteDate, ...e.ar.map(a => `À réaliser : ${a.libelle} (${a.etat})`)].filter(Boolean).join('\n') || '—',
          e.intervenants || '—',
          etatRapport(e),
        ]),
      })),
    })),
  };
}

const BLEU: [number, number, number] = [31, 78, 121];
const GRIS: [number, number, number] = [235, 235, 235];
const MARGE = 15;
const LARGEURS = [22, 48, 46, 41, 23];

export function buildHistoriquePdf(input: HistoriquePdfInput): ArrayBuffer {
  const doc = new jsPDF({ unit: 'mm', format: 'a4', compress: true });
  doc.setProperties({ title: latin1(input.titre), creator: 'PCR Manager' });
  const largeur = doc.internal.pageSize.getWidth();
  const hauteur = doc.internal.pageSize.getHeight();
  const utile = largeur - 2 * MARGE;
  const bas = hauteur - MARGE - 6;
  let y = MARGE;

  const nouvellePage = () => {
    doc.addPage();
    y = MARGE;
  };
  const place = (h: number) => {
    if (y + h > bas) {
      nouvellePage();
      return true;
    }
    return false;
  };

  // En-tête
  doc.setTextColor(0);
  doc.setFont('helvetica', 'bold');
  doc.setFontSize(13);
  doc.text(doc.splitTextToSize(latin1(input.etablissement), utile).slice(0, 2), largeur / 2, y + 5, { align: 'center' });
  y += 12;
  doc.setFontSize(14);
  doc.text(latin1(input.titre), largeur / 2, y, { align: 'center' });
  y += 7;
  doc.setFont('helvetica', 'normal');
  doc.setFontSize(9);
  for (const info of input.infos) {
    const lignes = doc.splitTextToSize(latin1(info), utile) as string[];
    doc.text(lignes, largeur / 2, y, { align: 'center' });
    y += 4.2 * lignes.length;
  }
  y += 3;

  const enteteTableau = () => {
    doc.setFillColor(...GRIS);
    doc.rect(MARGE, y, utile, 6, 'F');
    doc.setFont('helvetica', 'bold');
    doc.setFontSize(8.5);
    let x = MARGE;
    COLONNES_PDF.forEach((c, k) => {
      doc.text(latin1(c), x + 1.5, y + 4.2);
      x += LARGEURS[k];
    });
    y += 6;
  };

  if (input.sections.length === 0) {
    doc.setFont('helvetica', 'italic');
    doc.setFontSize(10);
    doc.text(latin1('Aucune entrée ne correspond aux filtres.'), largeur / 2, y + 5, { align: 'center' });
  }

  for (const section of input.sections) {
    place(24);
    doc.setFillColor(...BLEU);
    doc.rect(MARGE, y, utile, 7, 'F');
    doc.setTextColor(255);
    doc.setFont('helvetica', 'bold');
    doc.setFontSize(10);
    doc.text((doc.splitTextToSize(latin1(section.titre), utile - 4) as string[])[0] ?? '', MARGE + 2, y + 4.8);
    doc.setTextColor(0);
    y += 7;
    if (section.sousTitre) {
      doc.setFont('helvetica', 'normal');
      doc.setFontSize(8.5);
      const l = doc.splitTextToSize(latin1(section.sousTitre), utile - 4) as string[];
      doc.text(l, MARGE + 2, y + 4);
      y += 2 + 3.8 * l.length;
    }
    y += 1;
    for (const groupe of section.annees) {
      place(16);
      doc.setFont('helvetica', 'bold');
      doc.setFontSize(9.5);
      doc.text(latin1(groupe.annee), MARGE, y + 4.5);
      y += 6;
      enteteTableau();
      /** Nouvelle page au milieu d'un tableau : rappel de l'appareil et de l'année. */
      const rappel = () => {
        doc.setFont('helvetica', 'italic');
        doc.setFontSize(8.5);
        doc.text(latin1(`${section.titre} - ${groupe.annee} (suite)`), MARGE, y + 3.5);
        y += 5;
      };
      for (const ligne of groupe.lignes) {
        doc.setFont('helvetica', 'normal');
        doc.setFontSize(8.5);
        // `latin1` aplatit les retours à la ligne : on découpe d'abord, une ligne par information.
        const cellules = ligne.map((v, k) => v.split('\n').reduce<string[]>((acc, partie) => acc.concat(doc.splitTextToSize(latin1(partie), LARGEURS[k] - 3) as string[]), []));
        const h = Math.max(6, 2.6 + 3.6 * Math.max(...cellules.map(c => c.length)));
        if (place(h)) {
          rappel();
          enteteTableau();
        }
        doc.setFont('helvetica', 'normal');
        doc.setFontSize(8.5);
        let x = MARGE;
        cellules.forEach((c, k) => {
          doc.rect(x, y, LARGEURS[k], h);
          doc.text(c, x + 1.5, y + 4);
          x += LARGEURS[k];
        });
        y += h;
      }
      y += 3;
    }
    y += 2;
  }

  // Pied de page : numéro de page.
  const pages = doc.getNumberOfPages();
  for (let p = 1; p <= pages; p++) {
    doc.setPage(p);
    doc.setFont('helvetica', 'normal');
    doc.setFontSize(8);
    doc.setTextColor(110);
    doc.text(latin1(`${input.titre} - page ${p} / ${pages}`), largeur / 2, hauteur - MARGE + 4, { align: 'center' });
  }
  return doc.output('arraybuffer');
}

/** Nom de fichier proposé : « Historique_controles_AAAA-MM-JJ.pdf ». */
export function nomFichierHistorique(jour: string, designation?: string | null): string {
  const base = designation ? `Historique_${designation}` : 'Historique_controles';
  return `${base}_${jour}.pdf`.replace(/[^A-Za-z0-9._-]+/g, '_');
}
