import { useState, useEffect } from 'react';
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { api } from '../../lib/api';
import type { CompetenceRef } from '../../types/domain';
import { PageHead } from '../../components/ui/PageHead';
import { Table, THead, TBody, TR, TH, TD } from '../../components/ui/Table';
import { Card } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { Field, Input, Textarea, FormField, FormError } from '../../components/ui/FormField';
import { getErrorMessage } from '../../lib/errors';
import { Plus, Search, Pencil, Trash2 } from 'lucide-react';

type ModalMode = { type: 'create' } | { type: 'edit'; competence: CompetenceRef };

const normalizeLibelle = (s: string) =>
  s.normalize('NFD').replace(/\p{Diacritic}/gu, '').trim().toLowerCase().replace(/\s+/g, ' ');

type CompetenceField = 'libelle' | 'dureeMois' | 'alerteMois';

export interface CompetenceFormValues {
  libelle: string;
  permanente: boolean;
  dureeMois: string;
  alerteMois: string;
}

/** Validation côté client d'une compétence de référence. `others` = autres compétences (détection de doublon). */
export function validateCompetence(v: CompetenceFormValues, others: CompetenceRef[] = []): Partial<Record<CompetenceField, string>> {
  const errors: Partial<Record<CompetenceField, string>> = {};
  const lib = normalizeLibelle(v.libelle);
  if (!lib) {
    errors.libelle = 'Le libellé est obligatoire. Ex. Mise sous tension de l\'appareil.';
  } else if (others.some(c => normalizeLibelle(c.libelle) === lib)) {
    errors.libelle = 'Une compétence porte déjà ce libellé. Choisissez un autre libellé ou modifiez la compétence existante.';
  }
  if (!v.permanente) {
    const d = v.dureeMois.trim();
    const a = v.alerteMois.trim();
    if (!d) {
      errors.dureeMois = 'Indiquez la durée de validité en mois (ex. 12 pour un an), ou cochez « Durée de validité permanente ».';
    } else if (!/^\d+$/.test(d) || Number(d) < 1 || Number(d) > 600) {
      errors.dureeMois = 'La durée doit être un nombre entier de mois, entre 1 et 600. Ex. 12 ou 36.';
    }
    if (!a) {
      errors.alerteMois = 'Indiquez combien de mois avant la péremption l\'alerte doit apparaître. Ex. 3.';
    } else if (!/^\d+$/.test(a) || Number(a) < 1) {
      errors.alerteMois = 'L\'alerte doit être un nombre entier de mois, au moins 1. Ex. 3.';
    } else if (!errors.dureeMois && Number(a) > Number(d)) {
      errors.alerteMois = `L'alerte (${a} mois) ne peut pas dépasser la durée de validité (${d} mois).`;
    }
  }
  return errors;
}

function CompetenceModal({
  mode,
  onClose,
  nextOrdre,
  existing,
}: {
  mode: ModalMode;
  onClose: () => void;
  nextOrdre: number;
  existing: CompetenceRef[];
}) {
  const qc = useQueryClient();
  const [attempted, setAttempted] = useState(false);
  const [touched, setTouched] = useState<Partial<Record<CompetenceField, boolean>>>({});
  const [mutError, setMutError] = useState<string | null>(null);
  const [libelle, setLibelle] = useState(mode.type === 'edit' ? mode.competence.libelle : '');
  const [description, setDescription] = useState(mode.type === 'edit' ? mode.competence.description ?? '' : '');
  const [propreAppareil, setPropreAppareil] = useState(
    mode.type === 'edit' ? mode.competence.propre_appareil === 1 : true
  );
  const [permanente, setPermanente] = useState(
    mode.type === 'edit' ? mode.competence.duree_validite_mois === null : false
  );
  const [dureeMois, setDureeMois] = useState(
    mode.type === 'edit' && mode.competence.duree_validite_mois !== null
      ? String(mode.competence.duree_validite_mois)
      : ''
  );
  const [alerteMois, setAlerteMois] = useState(
    mode.type === 'edit' && mode.competence.duree_alerte_mois > 0 ? String(mode.competence.duree_alerte_mois) : '3'
  );

  useEffect(() => {
    const handler = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); };
    window.addEventListener('keydown', handler);
    return () => window.removeEventListener('keydown', handler);
  }, [onClose]);

  const others = existing.filter(c => mode.type === 'create' || c.id !== mode.competence.id);
  const errors = validateCompetence({ libelle, permanente, dureeMois, alerteMois }, others);
  const shown = (k: CompetenceField) => (attempted || touched[k] ? errors[k] : undefined);
  const blur = (k: CompetenceField) => () => setTouched(t => ({ ...t, [k]: true }));

  const payload = () => ({
    libelle: libelle.trim(),
    description: description.trim() || null,
    propreAppareil: propreAppareil ? 1 : 0,
    dureeValiditeMois: permanente ? null : Number(dureeMois.trim()),
    dureeAlerteMois: permanente ? 0 : Number(alerteMois.trim()),
  });

  const createMut = useMutation({
    mutationFn: () => api.competence.refCreate({ ...payload(), ordre: nextOrdre }),
    onSuccess: () => { qc.invalidateQueries({ queryKey: ['competences'] }); onClose(); },
    onError: (err: unknown) => setMutError(getErrorMessage(err, 'Impossible d\'ajouter la compétence')),
  });
  const updateMut = useMutation({
    mutationFn: () => {
      if (mode.type !== 'edit') return Promise.resolve();
      return api.competence.refUpdate({ id: mode.competence.id, ordre: mode.competence.ordre, ...payload() });
    },
    onSuccess: () => { qc.invalidateQueries({ queryKey: ['competences'] }); onClose(); },
    onError: (err: unknown) => setMutError(getErrorMessage(err, 'Impossible d\'enregistrer la compétence')),
  });

  const isPending = createMut.isPending || updateMut.isPending;

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    setAttempted(true);
    const first = (['libelle', 'dureeMois', 'alerteMois'] as const).find(k => errors[k]);
    if (first) {
      document.getElementById(`competence-${first}`)?.focus();
      return;
    }
    setMutError(null);
    if (mode.type === 'create') createMut.mutate();
    else updateMut.mutate();
  };

  return (
    <div className="fixed inset-0 bg-black/50 flex items-center justify-center z-50" onClick={onClose}>
      <div
        className="bg-surface rounded-xl shadow-xl w-full max-w-md p-6 space-y-4"
        onClick={e => e.stopPropagation()}
      >
        <h2 className="text-lg font-semibold">
          {mode.type === 'create' ? 'Ajouter une compétence' : 'Modifier la compétence'}
        </h2>
        <form onSubmit={handleSubmit} className="space-y-4" noValidate>
          <FormField label="Libellé" required hint="Intitulé court de la compétence. Ex. Mise sous tension de l'appareil." error={shown('libelle')}>
            <Input
              id="competence-libelle"
              value={libelle}
              onChange={e => setLibelle(e.target.value)}
              onBlur={blur('libelle')}
              placeholder="Ex. Mise sous tension de l'appareil"
              autoFocus
            />
          </FormField>
          <FormField label="Description (facultative)" hint="Ce que le travailleur doit savoir faire.">
            <Textarea
              id="competence-description"
              value={description}
              onChange={e => setDescription(e.target.value)}
              placeholder="Ex. Vérifier les sécurités, allumer le générateur puis la console"
              className="text-sm resize-none"
              rows={3}
            />
          </FormField>
          <Field>
            <label className="flex items-center gap-3">
              <input
                type="checkbox"
                checked={propreAppareil}
                onChange={e => setPropreAppareil(e.target.checked)}
                className="w-4 h-4"
              />
              <span className="text-sm">Propre à l'appareil</span>
            </label>
            <p className="text-[11px] leading-snug text-textSoft">
              Cochée : la compétence est validée appareil par appareil. Décochée : elle est générale.
            </p>
          </Field>
          <Field>
            <label className="flex items-center gap-3">
              <input
                type="checkbox"
                checked={permanente}
                onChange={e => setPermanente(e.target.checked)}
                className="w-4 h-4"
              />
              <span className="text-sm">Durée de validité permanente</span>
            </label>
            <p className="text-[11px] leading-snug text-textSoft">
              Cochée : la compétence n'expire jamais (pas de date de péremption).
            </p>
          </Field>
          {!permanente && (
            <div className="grid grid-cols-2 gap-3">
              <FormField label="Durée de validité (mois)" required hint="Ex. 12 (1 an) ou 36 (3 ans)" error={shown('dureeMois')}>
                <Input
                  id="competence-dureeMois"
                  inputMode="numeric"
                  value={dureeMois}
                  onChange={e => setDureeMois(e.target.value.replace(/\D/g, ''))}
                  onBlur={blur('dureeMois')}
                  placeholder="Ex. 12"
                />
              </FormField>
              <FormField label="Alerte avant péremption (mois)" required hint="Ex. 3 : alerte 3 mois avant" error={shown('alerteMois')}>
                <Input
                  id="competence-alerteMois"
                  inputMode="numeric"
                  value={alerteMois}
                  onChange={e => setAlerteMois(e.target.value.replace(/\D/g, ''))}
                  onBlur={blur('alerteMois')}
                  placeholder="Ex. 3"
                />
              </FormField>
            </div>
          )}
          <FormError>{mutError}</FormError>
          <div className="flex gap-2 justify-end pt-2">
            <Button type="button" variant="ghost" onClick={onClose}>Annuler</Button>
            <Button type="submit" variant="primary" disabled={isPending}>
              {isPending ? 'Enregistrement…' : mode.type === 'create' ? 'Ajouter' : 'Enregistrer'}
            </Button>
          </div>
        </form>
      </div>
    </div>
  );
}

function DeleteConfirmModal({ competence, onClose }: { competence: CompetenceRef; onClose: () => void }) {
  const qc = useQueryClient();
  const deleteMut = useMutation({
    mutationFn: () => api.competence.refDelete(competence.id),
    onSuccess: () => { qc.invalidateQueries({ queryKey: ['competences'] }); onClose(); },
  });

  useEffect(() => {
    const handler = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); };
    window.addEventListener('keydown', handler);
    return () => window.removeEventListener('keydown', handler);
  }, [onClose]);

  return (
    <div className="fixed inset-0 bg-black/50 flex items-center justify-center z-50" onClick={onClose}>
      <div
        className="bg-surface rounded-xl shadow-xl w-full max-w-sm p-6 space-y-4"
        onClick={e => e.stopPropagation()}
      >
        <h2 className="text-lg font-semibold">Supprimer la compétence ?</h2>
        <p className="text-textSoft text-[14px]">
          <strong>{competence.libelle}</strong> sera supprimée définitivement.
          Les validations des travailleurs associées à cette compétence seront également supprimées.
        </p>
        {deleteMut.isError && (
          <FormError>{getErrorMessage(deleteMut.error, 'Impossible de supprimer cette compétence')}</FormError>
        )}
        <div className="flex gap-2 justify-end">
          <Button variant="ghost" onClick={onClose}>Annuler</Button>
          <Button
            variant="dangerGhost"
            onClick={() => deleteMut.mutate()}
            disabled={deleteMut.isPending}
          >
            {deleteMut.isPending ? 'Suppression…' : 'Supprimer'}
          </Button>
        </div>
      </div>
    </div>
  );
}

export default function CompetencesList() {
  const [modal, setModal] = useState<ModalMode | null>(null);
  const [deleteTarget, setDeleteTarget] = useState<CompetenceRef | null>(null);
  const [search, setSearch] = useState('');
  const [debouncedSearch, setDebouncedSearch] = useState('');
  const [displayLimit, setDisplayLimit] = useState(50);

  useEffect(() => {
    const timer = setTimeout(() => {
      setDebouncedSearch(search);
    }, 150);
    return () => clearTimeout(timer);
  }, [search]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey && e.key === 'n') { e.preventDefault(); setModal({ type: 'create' }); }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  const { data: competences = [], isLoading, error } = useQuery({
    queryKey: ['competences'],
    queryFn: () => api.competence.list(),
  });

  const nextOrdre = competences.length > 0 ? Math.max(...competences.map(c => c.ordre)) + 1 : 1;

  const normalize = (str: string) =>
    str.normalize('NFD').replace(/\p{Diacritic}/gu, '').toLowerCase();

  const filtered = competences.filter(c => {
    const searchLower = normalize(debouncedSearch);
    return (
      normalize(c.libelle).includes(searchLower) ||
      (c.description && normalize(c.description).includes(searchLower))
    );
  });

  const sorted = [...filtered].sort((a, b) =>
    a.libelle.localeCompare(b.libelle, 'fr', { sensitivity: 'base' })
  );

  const displayed = sorted.slice(0, displayLimit);
  const remaining = sorted.length - displayLimit;

  return (
    <div className="space-y-4">
      <PageHead
        title="Bibliothèque de compétences"
        sub="Gérez les compétences radioprotection de votre établissement"
        actions={
          <Button variant="primary" onClick={() => setModal({ type: 'create' })} title="Ajouter une compétence (CTRL+N)" className="inline-flex items-center gap-2">
            <Plus size={14} />
            Ajouter une compétence
          </Button>
        }
      />

      <div>
        <Card>
          {isLoading && (
            <div className="p-8 text-center text-textSoft text-[14px]">Chargement…</div>
          )}
          {error && (
            <div className="p-8 text-center text-danger text-[14px]">{getErrorMessage(error, 'Impossible de charger les compétences')}</div>
          )}
          {!isLoading && !error && (
            <>
              <div className="flex items-center gap-3 p-4 border-b border-border">
                <Search size={18} className="text-textSoft flex-shrink-0" />
                <input
                  type="text"
                  value={search}
                  onChange={e => setSearch(e.target.value)}
                  placeholder="Rechercher par libellé ou description…"
                  className="flex-1 px-3 py-2 border border-border rounded text-sm bg-background"
                />
                <span className="text-textSoft text-sm whitespace-nowrap flex-shrink-0">
                  {filtered.length} {filtered.length === 1 ? 'compétence' : 'compétences'} (sur {competences.length})
                </span>
              </div>

              <Table>
                <THead className="sticky top-0 bg-surface z-10">
                  <TR>
                    <TH>Libellé</TH>
                    <TH>Validité</TH>
                    <TH>Alerte</TH>
                    <TH className="text-right">Actions</TH>
                  </TR>
                </THead>
                <TBody>
                  {displayed.length === 0 && (
                    <TR>
                      <TD colSpan={4}>
                        <span className="text-textSoft text-[13px]">
                          {search ? 'Aucun résultat' : 'Aucune compétence définie'}
                        </span>
                      </TD>
                    </TR>
                  )}
                  {displayed.map(c => (
                    <TR key={c.id}>
                      <TD>
                        <div>
                          <div className="flex items-center gap-2">
                            <span className="font-semibold text-[14px]">{c.libelle}</span>
                            <span
                              className={`inline-block px-2 py-1 text-xs font-medium rounded border ${
                                c.propre_appareil === 1
                                  ? 'border-accentSoftBorder bg-accentSoft text-accent'
                                  : 'border-border text-textSoft'
                              }`}
                              title={c.propre_appareil === 1
                                ? 'Validée appareil par appareil pour chaque travailleur'
                                : 'Validée une seule fois par travailleur, quel que soit l’appareil'}
                            >
                              {c.propre_appareil === 1 ? 'Par appareil' : 'Générale'}
                            </span>
                          </div>
                          {c.description && (
                            <div className="text-textSoft text-xs mt-0.5">{c.description}</div>
                          )}
                        </div>
                      </TD>
                      <TD>
                        <span className="text-[13px]">
                          {c.duree_validite_mois === null ? 'Permanente' : `${c.duree_validite_mois} mois`}
                        </span>
                      </TD>
                      <TD>
                        <span className="text-[13px]">
                          {c.duree_validite_mois === null ? '—' : `${c.duree_alerte_mois} mois`}
                        </span>
                      </TD>
                      <TD className="text-right">
                        <div className="flex gap-1.5 justify-end">
                          <button
                            onClick={() => setModal({ type: 'edit', competence: c })}
                            className="inline-flex items-center gap-1.5 px-2.5 py-1.5 text-xs font-medium rounded-md border border-border hover:bg-surface2 transition-colors"
                          >
                            <Pencil size={12} />
                            Éditer
                          </button>
                          <button
                            onClick={() => setDeleteTarget(c)}
                            className="inline-flex items-center gap-1.5 px-2.5 py-1.5 text-xs font-medium rounded-md border border-dangerBorder text-danger hover:bg-dangerBg transition-colors"
                          >
                            <Trash2 size={12} />
                            Supprimer
                          </button>
                        </div>
                      </TD>
                    </TR>
                  ))}
                </TBody>
              </Table>

              {remaining > 0 && (
                <div className="p-4 border-t border-border text-center">
                  <Button
                    variant="ghost"
                    onClick={() => setDisplayLimit(prev => prev + 50)}
                  >
                    Afficher 50 de plus ({remaining} restantes)
                  </Button>
                </div>
              )}
            </>
          )}
        </Card>
      </div>

      {modal && <CompetenceModal mode={modal} onClose={() => setModal(null)} nextOrdre={nextOrdre} existing={competences} />}
      {deleteTarget && (
        <DeleteConfirmModal competence={deleteTarget} onClose={() => setDeleteTarget(null)} />
      )}
    </div>
  );
}
