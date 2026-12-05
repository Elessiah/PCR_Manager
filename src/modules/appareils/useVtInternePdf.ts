// Export PDF d'une VT interne saisie avec la grille (lot H) : construit localement (jsPDF),
// enregistré seulement là où l'utilisateur le choisit (fenêtre d'enregistrement du backend),
// aucun fichier temporaire ; « PDF enregistré » (comme l'évaluation, lot F).

import { useState } from 'react';
import { toast } from 'sonner';
import { api } from '../../lib/api';
import { getErrorMessage } from '../../lib/errors';
import { nomFichierVtPdf } from '../../lib/vtInterne';
import { buildVtInternePdf } from '../../lib/pdf/vtInternePdf';
import { versBase64 } from '../../lib/pdf/gridPdf';
import type { Appareil, VtInterneGrille } from '../../types/domain';

export function useVtInternePdf() {
  const [enCours, setEnCours] = useState<number | null>(null);

  const exporter = async (grille: VtInterneGrille, appareil: Appareil) => {
    if (enCours !== null) return;
    setEnCours(grille.verification_id);
    try {
      const [etablissement, logo] = await Promise.all([
        api.etablissement.get(appareil.etablissement_id),
        api.etablissement.logoGet(appareil.etablissement_id).catch(() => null),
      ]);
      const octets = buildVtInternePdf(etablissement, logo, appareil, grille);
      const enregistre = await api.vtInterne.pdfEnregistrer({
        verificationId: grille.verification_id,
        nomFichier: nomFichierVtPdf(appareil.designation, grille.date_realisation),
        fileB64: versBase64(octets),
      });
      if (enregistre) toast.success('PDF enregistré');
    } catch (err) {
      toast.error(getErrorMessage(err, "Impossible d'exporter la vérification en PDF"));
    } finally {
      setEnCours(null);
    }
  };

  return { exporter, enCours };
}
