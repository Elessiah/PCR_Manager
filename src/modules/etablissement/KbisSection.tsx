import React, { useRef, useState } from 'react';
import { useMutation } from '@tanstack/react-query';
import { Button } from '../../components/ui/Button';
import { Card, CardBody, CardHead, CardTitle } from '../../components/ui/Card';
import { Field, Label, Input } from '../../components/ui/FormField';
import type { Etablissement } from '../../types/domain';
import { api } from '../../lib/api';
import { formatDateFr } from '../../lib/dates';
import { getErrorMessage } from '../../lib/errors';
import { formatSiret, normalizeSiret, validateSiret } from '../../lib/formats';

interface KbisSectionProps {
  etablissement: Etablissement;
  isEditing?: boolean;
}

export default function KbisSection({
  etablissement,
  isEditing = false,
}: KbisSectionProps) {
  const fileInputRef = useRef<HTMLInputElement>(null);
  const [siret, setSiret] = useState(etablissement.siret || '');
  const [siretError, setSiretError] = useState<string | null>(null);
  const [uploadError, setUploadError] = useState<string | null>(null);
  const [uploadedFile, setUploadedFile] = useState<{
    name: string;
    uploadedAt: string;
  } | null>(null);

  const uploadMutation = useMutation({
    mutationFn: async (file: File) => {
      const errorMsg = validateSiret(siret);
      if (errorMsg) {
        setSiretError(errorMsg);
        throw new Error(errorMsg);
      }

      return api.document.upload({
        entityType: 'etablissement',
        entityId: etablissement.id,
        typeDocument: 'kbis',
        nomFichier: file.name,
        sourcePath: file.name,
      });
    },
    onSuccess: doc => {
      setUploadedFile({
        name: doc.nom_fichier,
        uploadedAt: doc.uploaded_at,
      });
      setSiretError(null);
      if (fileInputRef.current) {
        fileInputRef.current.value = '';
      }
    },
    onError: err => {
      setUploadError(getErrorMessage(err, 'Impossible de charger le K-Bis'));
    },
  });

  const handleSiretChange = (value: string) => {
    const cleanValue = value.replace(/[^\d\s]/g, '');
    setSiret(cleanValue);
    // Pas d'erreur pendant la frappe : seulement mise à jour d'une erreur déjà affichée.
    setSiretError(prev => (prev ? validateSiret(cleanValue) : null));
  };

  const handleFileSelect = (event: React.ChangeEvent<HTMLInputElement>) => {
    const file = event.currentTarget.files?.[0];
    if (file) {
      if (file.type !== 'application/pdf') {
        setSiretError(`« ${file.name} » n'est pas un PDF. Sélectionnez l'extrait Kbis au format PDF (ex. kbis-2025.pdf).`);
        return;
      }
      uploadMutation.mutate(file);
    }
  };

  return (
    <Card>
      <CardHead>
        <CardTitle>Document K-Bis</CardTitle>
      </CardHead>
      <CardBody className="space-y-4">
        {/* SIRET Display/Edit */}
        <div className="flex items-end gap-4">
          <div className="flex-1">
            <Field>
              <Label>Numéro SIRET</Label>
              {isEditing ? (
                <>
                  <Input
                    value={siret}
                    onChange={e => handleSiretChange(e.target.value)}
                    onBlur={() => {
                      const err = validateSiret(siret);
                      setSiretError(err);
                      if (siret && !err) setSiret(formatSiret(siret));
                    }}
                    inputMode="numeric"
                    maxLength={20}
                    placeholder="Ex. 732 829 320 00074"
                    className="font-mono"
                    invalid={!!siretError}
                  />
                  {siretError ? (
                    <p role="alert" className="text-xs text-danger mt-1">{siretError}</p>
                  ) : (
                    <p className="text-[11px] text-textSoft mt-1">14 chiffres, espaces acceptés. Ex. 732 829 320 00074</p>
                  )}
                </>
              ) : (
                <div className="px-3 py-2 bg-surface2 border border-border rounded text-sm text-text font-mono">
                  {siret ? formatSiret(normalizeSiret(siret)) : '—'}
                </div>
              )}
            </Field>
          </div>
          {!isEditing && siret && !siretError && (
            <div className="px-3 py-1 bg-accentSoft text-accent text-xs font-medium rounded">
              Valide
            </div>
          )}
        </div>

        {/* File Upload Section */}
        <div className="border border-dashed border-border rounded-lg p-6 text-center bg-surface2">
          {uploadedFile ? (
            <div className="space-y-3">
              <div className="flex justify-center">
                <div className="w-12 h-16 bg-danger/10 rounded flex items-center justify-center text-danger text-xs font-bold">
                  PDF
                </div>
              </div>
              <div>
                <p className="text-sm font-medium text-text">{uploadedFile.name}</p>
                <p className="text-xs text-textMuted mt-1">
                  Mis à jour le {formatDateFr(uploadedFile.uploadedAt)}
                </p>
              </div>
              <div className="flex gap-2 justify-center pt-2">
                {isEditing && (
                  <Button
                    size="sm"
                    variant="default"
                    onClick={() => fileInputRef.current?.click()}
                    disabled={uploadMutation.isPending}
                  >
                    {uploadMutation.isPending ? 'Chargement...' : 'Remplacer'}
                  </Button>
                )}
                <Button size="sm" variant="primary">
                  Télécharger
                </Button>
              </div>
            </div>
          ) : (
            <div className="space-y-2">
              <p className="text-sm text-textMuted">
                Aucun document K-Bis chargé
              </p>
              {isEditing && (
                <Button
                  size="sm"
                  variant="primary"
                  onClick={() => fileInputRef.current?.click()}
                  disabled={uploadMutation.isPending || !!siretError}
                >
                  {uploadMutation.isPending ? 'Chargement...' : 'Charger le PDF'}
                </Button>
              )}
            </div>
          )}

          <input
            ref={fileInputRef}
            type="file"
            accept="application/pdf"
            className="hidden"
            onChange={handleFileSelect}
            disabled={uploadMutation.isPending}
          />
        </div>

        {uploadMutation.isError && uploadError && (
          <p role="alert" className="text-sm text-danger">
            {uploadError}
          </p>
        )}
      </CardBody>
    </Card>
  );
}
