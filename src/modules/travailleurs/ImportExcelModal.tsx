import { useEffect, useRef, useState } from 'react';
import { useMutation, useQueryClient } from '@tanstack/react-query';
import { api } from '../../lib/api';
import { getErrorMessage } from '../../lib/errors';
import { useClicFond } from '../../hooks/useClicFond';
import { useFocusTrap } from '../../lib/useFocusTrap';
import { useEtablissementId } from '../../context/EtablissementActifContext';
import { Badge } from '../../components/ui/Badge';
import { Button } from '../../components/ui/Button';
import { FormError } from '../../components/ui/FormField';
import { Table, THead, TBody, TR, TH, TD } from '../../components/ui/Table';
import type { ApercuImportTravailleurs, LigneApercuImport, StatutLigneImport } from '../../types/domain';

/** « 1 travailleur », « 3 travailleurs ». */
export function travailleursLabel(n: number): string {
  return `${n} travailleur${n > 1 ? 's' : ''}`;
}

const STATUTS: Record<StatutLigneImport, { label: string; variant: 'ok' | 'neutral' | 'danger' }> = {
  a_importer: { label: 'À importer', variant: 'ok' },
  deja_present: { label: 'Déjà présent', variant: 'neutral' },
  erreur: { label: 'Erreur', variant: 'danger' },
};

function Motifs({ ligne }: { ligne: LigneApercuImport }) {
  const motifs = [
    ...ligne.erreurs.map(m => ({ ...m, type: 'erreur' as const })),
    ...ligne.avertissements.map(m => ({ ...m, type: 'avertissement' as const })),
  ];
  if (motifs.length === 0 && !ligne.doublon) return <span className="text-textSoft">—</span>;
  return (
    <ul className="espace-y-1">
      {ligne.doublon && <li className="text-textMuted">{ligne.doublon}</li>}
      {motifs.map((m, i) => (
        <li key={i} className={m.type === 'erreur' ? 'text-danger' : 'text-warn'}>
          <span className="font-semibold">{m.type === 'erreur' ? 'Erreur' : 'Avertissement'} · {m.colonne}</span> : {m.message}
        </li>
      ))}
    </ul>
  );
}

function Compteur({ valeur, label, testId }: { valeur: number; label: string; testId: string }) {
  return (
    <div className="flex-1 border border-border rounded px-3 py-2 bg-surface2" data-testid={testId}>
      <div className="font-mono text-lg font-semibold">{valeur}</div>
      <div className="text-xs text-textMuted">{label}</div>
    </div>
  );
}

/**
 * Aperçu d'un import de travailleurs depuis Excel (lot V) : rien n'est écrit avant
 * « Importer N travailleurs », et l'application refait toute l'analyse à ce moment-là.
 */
export default function ImportExcelModal({ apercu, onClose }: { apercu: ApercuImportTravailleurs; onClose: () => void }) {
  const etablissementId = useEtablissementId();
  const qc = useQueryClient();
  const [importes, setImportes] = useState<number | null>(null);
  const [erreur, setErreur] = useState<string | null>(null);
  // Un refus consomme l'analyse côté application : il faut alors relancer l'import.
  const [refuse, setRefuse] = useState(false);
  const dialogRef = useRef<HTMLDivElement>(null);
  useFocusTrap(dialogRef);
  // Le focus entre dans la fenêtre à l'ouverture (lecteur d'écran : le titre est annoncé).
  useEffect(() => { dialogRef.current?.focus(); }, []);

  const termine = importes !== null;
  const etablissementChange = etablissementId !== apercu.etablissement_id;

  const { mutate, isPending } = useMutation({
    mutationFn: () => api.travailleur.importExcelAppliquer({
      jeton: apercu.jeton,
      etablissementId,
      attendus: apercu.a_importer,
    }),
    onSuccess: (n) => {
      setImportes(n);
      qc.invalidateQueries({ queryKey: ['travailleurs'] });
      qc.invalidateQueries({ queryKey: ['habilitation'] });
    },
    onError: (err: unknown) => {
      setRefuse(true);
      setErreur(getErrorMessage(err, 'Impossible d\'importer les travailleurs'));
    },
  });

  const fermer = () => {
    // Pendant l'écriture, rien ne ferme la fenêtre (Échap compris) : le compte rendu doit s'afficher.
    if (isPending) return;
    // Abandon de l'aperçu : l'analyse gardée par l'application est effacée (sans effet si déjà consommée).
    if (!termine && !refuse) api.travailleur.importExcelAbandonner().catch(() => undefined);
    onClose();
  };
  const fermerRef = useRef(fermer);
  fermerRef.current = fermer;

  useEffect(() => {
    const handler = (e: KeyboardEvent) => { if (e.key === 'Escape') fermerRef.current(); };
    window.addEventListener('keydown', handler);
    return () => window.removeEventListener('keydown', handler);
  }, []);

  const fond = useClicFond(fermer);
  const peutImporter = apercu.a_importer > 0 && !etablissementChange && !refuse && !isPending;

  return (
    <div ref={fond.fondRef} style={{ marginTop: 0 }} className="fixed inset-0 bg-black/50 flex items-center justify-center z-50 overflow-y-auto py-8" onMouseDown={fond.onMouseDown} onClick={fond.onClick}>
      <div
        ref={dialogRef}
        role="dialog" aria-modal="true" aria-labelledby="import-excel-titre" aria-describedby={termine ? undefined : 'import-excel-intro'}
        tabIndex={-1}
        className="bg-surface border border-border rounded-lg shadow-lg w-full max-w-3xl p-6 m-auto outline-hidden"
        onClick={(e) => e.stopPropagation()}
        data-testid="import-excel-modal"
      >
        <h2 id="import-excel-titre" className="text-lg font-semibold mb-1">
          {termine ? 'Import terminé' : 'Importer depuis Excel : aperçu'}
        </h2>

        {termine ? (
          <div className="espace-y-3" data-testid="import-excel-rapport" role="status">
            <p className="text-sm">
              {importes === 0 ? 'Aucun travailleur n\'a été ajouté.' : `${travailleursLabel(importes)} ajouté${importes > 1 ? 's' : ''} à l'établissement.`}
            </p>
            {(apercu.deja_presents > 0 || apercu.erreurs > 0) && (
              <p className="text-xs text-textMuted">
                Non importés : {apercu.deja_presents} déjà présent{apercu.deja_presents > 1 ? 's' : ''},{' '}
                {apercu.erreurs} ligne{apercu.erreurs > 1 ? 's' : ''} en erreur. Corrigez le fichier puis relancez
                l'import : les travailleurs déjà présents seront ignorés.
              </p>
            )}
            <p className="text-xs text-textMuted">
              Les fonctions ou catégories non reconnues sont restées vides : complétez-les sur la fiche de chaque travailleur.
            </p>
            <div className="flex justify-end pt-2">
              <Button variant="primary" type="button" onClick={onClose} autoFocus>Fermer</Button>
            </div>
          </div>
        ) : (
          <div className="espace-y-4">
            <p id="import-excel-intro" className="text-xs text-textSoft">
              Rien n'est encore enregistré. Seules les lignes « À importer » seront ajoutées ; une fiche existante
              n'est jamais modifiée. La durée de la visite médicale vient de son échéance en années (12 mois si
              elle est vide). Les échéances des formations, « à faire avant le », VALIDE, secteur d'activité,
              Habilitation et APVL ne sont pas reprises.
            </p>

            <div className="flex">
              <Compteur valeur={apercu.a_importer} label="à importer" testId="import-excel-compte-a-importer" />
              <div className="w-3" />
              <Compteur valeur={apercu.deja_presents} label={`déjà présent${apercu.deja_presents > 1 ? 's' : ''}`} testId="import-excel-compte-deja-presents" />
              <div className="w-3" />
              <Compteur valeur={apercu.erreurs} label={`erreur${apercu.erreurs > 1 ? 's' : ''}`} testId="import-excel-compte-erreurs" />
            </div>

            {apercu.lignes.length === 0 && (
              <p className="text-sm text-textMuted" role="status" data-testid="import-excel-vide">
                Aucune ligne de travailleur n'a été trouvée dans le fichier. Vérifiez qu'il suit le modèle
                (« Télécharger le modèle ») et que les travailleurs sont dans la première feuille.
              </p>
            )}
            <div className="border border-border rounded overflow-y-auto" style={{ maxHeight: '45vh' }} tabIndex={0} role="region" aria-label="Lignes du fichier">
              <Table>
                <THead>
                  <TR>
                    <TH className="w-16">Ligne</TH>
                    <TH>Nom</TH>
                    <TH>Prénom</TH>
                    <TH>Statut</TH>
                    <TH>Détail</TH>
                  </TR>
                </THead>
                <TBody>
                  {apercu.lignes.map(l => (
                    <TR key={l.ligne} data-testid={`import-excel-ligne-${l.ligne}`}>
                      <TD className="font-mono text-textMuted">{l.ligne}</TD>
                      <TD className="font-semibold uppercase">{l.nom || '—'}</TD>
                      <TD>{l.prenom || '—'}</TD>
                      <TD><Badge variant={STATUTS[l.statut].variant}>{STATUTS[l.statut].label}</Badge></TD>
                      <TD className="text-xs"><Motifs ligne={l} /></TD>
                    </TR>
                  ))}
                </TBody>
              </Table>
            </div>

            {etablissementChange && !refuse && (
              <FormError>
                L'établissement actif a changé depuis l'analyse du fichier : fermez cet aperçu et relancez
                « Importer depuis Excel » dans l'établissement voulu.
              </FormError>
            )}
            <FormError>{erreur}</FormError>

            <div className="flex justify-end pt-2">
              <Button variant="ghost" type="button" onClick={fermer} disabled={isPending}>
                {refuse ? 'Fermer' : 'Annuler'}
              </Button>
              <Button variant="primary" type="button" className="ml-3" onClick={() => mutate()} disabled={!peutImporter} data-testid="import-excel-confirmer">
                {isPending ? 'Import en cours…' : `Importer ${travailleursLabel(apercu.a_importer)}`}
              </Button>
            </div>
          </div>
        )}
      </div>
    </div>
  );
}
