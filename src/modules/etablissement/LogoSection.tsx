// Logo de l'établissement (lot F, décision de l'utilisateur) : stocké dans la base chiffrée,
// inclus dans la sauvegarde chiffrée, imprimé en tête des PDF (évaluations). PNG ou JPEG,
// 512 Ko au plus (vérifié aussi par le backend, au contenu du fichier).

import React, { useRef, useState } from 'react';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { ImageUp, Trash2 } from 'lucide-react';
import { api } from '../../lib/api';
import { Button } from '../../components/ui/Button';
import { Card, CardBody, CardHead, CardTitle } from '../../components/ui/Card';
import { FormError } from '../../components/ui/FormField';
import { getErrorMessage } from '../../lib/errors';

export const LOGO_MAX_OCTETS = 512 * 1024;
export const logoKey = (etablissementId: number) => ['etablissementLogo', etablissementId] as const;

/** Contrôle côté client avant l'envoi (le backend vérifie aussi le contenu). */
export function verifierFichierLogo(fichier: Pick<File, 'type' | 'size' | 'name'>): string | null {
  const nom = fichier.name.toLowerCase();
  const typeOk = ['image/png', 'image/jpeg'].includes(fichier.type) || /\.(png|jpe?g)$/.test(nom);
  if (!typeOk) return 'Le logo doit être une image PNG ou JPEG. Choisissez un autre fichier.';
  if (fichier.size > LOGO_MAX_OCTETS) return 'Le logo est trop volumineux (512 Ko au plus). Choisissez une image plus légère.';
  if (fichier.size === 0) return 'Ce fichier est vide. Choisissez une image PNG ou JPEG.';
  return null;
}

function lireBase64(fichier: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const lecteur = new FileReader();
    lecteur.onload = () => {
      const bytes = new Uint8Array(lecteur.result as ArrayBuffer);
      let bin = '';
      for (let i = 0; i < bytes.length; i += 0x8000) bin += String.fromCharCode(...bytes.subarray(i, i + 0x8000));
      resolve(btoa(bin));
    };
    lecteur.onerror = () => reject(new Error('lecture'));
    lecteur.readAsArrayBuffer(fichier);
  });
}

export default function LogoSection({ etablissementId }: { etablissementId: number }) {
  const qc = useQueryClient();
  const input = useRef<HTMLInputElement>(null);
  const [erreur, setErreur] = useState<string | null>(null);
  const [envoi, setEnvoi] = useState(false);
  const [confirmerRetrait, setConfirmerRetrait] = useState(false);
  const { data: logo } = useQuery({
    queryKey: logoKey(etablissementId),
    queryFn: () => api.etablissement.logoGet(etablissementId),
  });

  const choisir = async (e: React.ChangeEvent<HTMLInputElement>) => {
    const fichier = e.target.files?.[0];
    e.target.value = '';
    if (!fichier) return;
    const err = verifierFichierLogo(fichier);
    setErreur(err);
    if (err) return;
    setEnvoi(true);
    try {
      await api.etablissement.logoSet(etablissementId, await lireBase64(fichier));
      await qc.invalidateQueries({ queryKey: logoKey(etablissementId) });
      toast.success('Logo enregistré');
    } catch (err) {
      setErreur(getErrorMessage(err, "Impossible d'enregistrer le logo"));
    } finally {
      setEnvoi(false);
    }
  };

  const retirer = async () => {
    setEnvoi(true);
    setErreur(null);
    try {
      await api.etablissement.logoDelete(etablissementId);
      await qc.invalidateQueries({ queryKey: logoKey(etablissementId) });
      setConfirmerRetrait(false);
      toast.success('Logo retiré');
    } catch (err) {
      setErreur(getErrorMessage(err, 'Impossible de retirer le logo'));
    } finally {
      setEnvoi(false);
    }
  };

  return (
    <Card className="xl:col-span-2">
      <CardHead>
        <CardTitle>Logo</CardTitle>
      </CardHead>
      <CardBody className="espace-y-3">
        <div className="flex items-center gap-4">
          <div className="w-32 h-20 border border-border rounded bg-surface2 flex items-center justify-center overflow-hidden">
            {logo ? (
              <img src={`data:${logo.mime};base64,${logo.base64}`} alt="Logo de l'établissement" className="max-w-full max-h-full object-contain" />
            ) : (
              <span className="text-xs text-textSoft">Aucun logo</span>
            )}
          </div>
          <div className="espace-y-2">
            <p className="text-xs text-textSoft">
              Imprimé en tête des PDF (évaluations des compétences). Image PNG ou JPEG, 512 Ko et 4000 × 4000 pixels au plus.
            </p>
            <div className="flex gap-2">
              <input
                ref={input}
                type="file"
                accept="image/png,image/jpeg"
                className="hidden"
                onChange={choisir}
                aria-label="Choisir le logo de l'établissement"
                data-testid="logo-input"
              />
              <Button type="button" size="sm" disabled={envoi} onClick={() => input.current?.click()} className="gap-1.5">
                <ImageUp size={13} /> {logo ? 'Remplacer le logo' : 'Choisir un logo'}
              </Button>
              {logo && !confirmerRetrait && (
                <Button type="button" size="sm" variant="dangerGhost" disabled={envoi} onClick={() => setConfirmerRetrait(true)} className="gap-1.5">
                  <Trash2 size={13} /> Retirer le logo
                </Button>
              )}
              {logo && confirmerRetrait && (
                <div className="flex flex-wrap items-center gap-1.5" role="group" aria-label="Confirmer le retrait du logo">
                  <span className="text-xs text-danger">Retirer le logo ?</span>
                  <Button type="button" size="sm" variant="dangerGhost" disabled={envoi} onClick={retirer}>
                    {envoi ? 'Retrait…' : 'Retirer'}
                  </Button>
                  <Button type="button" size="sm" variant="ghost" disabled={envoi} onClick={() => setConfirmerRetrait(false)} autoFocus>
                    Annuler
                  </Button>
                </div>
              )}
            </div>
          </div>
        </div>
        <FormError>{erreur}</FormError>
      </CardBody>
    </Card>
  );
}
