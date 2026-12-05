// Export PDF d'une évaluation terminée (lot F) : construit localement (jsPDF), enregistré via la
// fenêtre d'enregistrement du backend, jamais ouvert ; « PDF enregistré » seulement (décisions
// de l'utilisateur). Un brouillon n'est jamais exporté.

import { useState } from 'react';
import { toast } from 'sonner';
import { api } from '../../lib/api';
import { getErrorMessage } from '../../lib/errors';
import { nomFichierPdf } from '../../lib/evaluationGrille';
import { buildEvaluationPdf } from '../../lib/pdf/evaluationPdf';
import { versBase64 } from '../../lib/pdf/gridPdf';
import type { Evaluation, Travailleur } from '../../types/domain';

export function useEvaluationPdf() {
  const [enCours, setEnCours] = useState<number | null>(null);

  const exporter = async (evaluation: Evaluation, travailleur: Travailleur) => {
    if (evaluation.brouillon || enCours !== null) return;
    setEnCours(evaluation.id);
    try {
      const [etablissement, logo] = await Promise.all([
        api.etablissement.get(travailleur.etablissement_id).catch(() => null),
        api.etablissement.logoGet(travailleur.etablissement_id).catch(() => null),
      ]);
      const octets = buildEvaluationPdf(etablissement, logo, travailleur, evaluation);
      const enregistre = await api.evaluation.pdfEnregistrer({
        evaluationId: evaluation.id,
        nomFichier: nomFichierPdf(travailleur.nom, travailleur.prenom, evaluation.date_evaluation),
        fileB64: versBase64(octets),
      });
      if (enregistre) toast.success('PDF enregistré');
    } catch (err) {
      toast.error(getErrorMessage(err, "Impossible d'exporter l'évaluation en PDF"));
    } finally {
      setEnCours(null);
    }
  };

  return { exporter, enCours };
}
