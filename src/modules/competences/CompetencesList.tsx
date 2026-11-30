import { useState, useEffect, useRef } from 'react';
import { useFocusTrap } from '../../lib/useFocusTrap';
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { api } from '../../lib/api';
import type { Appareil, AppareilCompetenceLink, CompetenceRef } from '../../types/domain';
import { PageHead } from '../../components/ui/PageHead';
import { Table, THead, TBody, TR, TH, TD } from '../../components/ui/Table';
import { Card } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { Field, Input, Textarea, FormField, FormError } from '../../components/ui/FormField';
import { getErrorMessage } from '../../lib/errors';
import { Plus, Search, Pencil, Trash2 } from 'lucide-react';

type ModalMode = { type: 'create' } | { type: 'edit'; competence: CompetenceRef };

/** Appareils (liste + liens « compétence requise ») : la page Compétences est le seul endroit où on les gère. */
function useAppareilsEtLiens() {
  const { data: appareils } = useQuery({
    queryKey: ['appareils'],
    queryFn: () => api.appareil.list(),
  });
  const { data: links, isSuccess: linksLoaded } = useQuery({
    queryKey: ['appareilCompetenceLinks'],
    queryFn: () => api.appareil.competenceLinks(),
  });
  return { appareils: appareils ?? [], links: links ?? [], linksLoaded };
}

/** Caches à rafraîchir après une modification de compétence ou de ses appareils concernés. */
function invalidateCompetenceQueries(qc: ReturnType<typeof useQueryClient>) {
  for (const key of ['competences', 'competenceRefs', 'competence_list', 'appareilCompetenceLinks', 'appareilCompetences', 'competence', 'competenceGeneral', 'habilitation', 'habilitationRaw']) {
    qc.invalidateQueries({ queryKey: [key] });
  }
}

/** Identifiants des appareils qui exigent la compétence `competenceRefId`. */
export function appareilsRequis(links: AppareilCompetenceLink[], competenceRefId: number): number[] {
  return links.filter(l => l.competence_ref_id === competenceRefId).map(l => l.appareil_id);
}

/** Liens à ajouter / retirer pour passer de `before` à `after` (identifiants d'appareils). */
export function diffAppareils(before: number[], after: number[]): { added: number[]; removed: number[] } {
  return {
    added: after.filter(id => !before.includes(id)),
    removed: before.filter(id => !after.includes(id)),
  };
}

/** Désignations des appareils (ordre alphabétique) ; les identifiants inconnus sont ignorés. */
export function designationsAppareils(appareils: Appareil[], ids: number[]): string[] {
  return appareils
    .filter(a => ids.includes(a.id))
    .map(a => a.designation)
    .sort((x, y) => x.localeCompare(y, 'fr', { sensitivity: 'base' }));
}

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
  const { appareils, links, linksLoaded } = useAppareilsEtLiens();
  // Compétence déjà créée lors d'un enregistrement dont les liens ont échoué : on la met à jour au lieu d'en recréer une.
  const [created, setCreated] = useState<CompetenceRef | null>(null);
  const editedId = mode.type === 'edit' ? mode.competence.id : created?.id ?? null;
  const initialAppareils = editedId === null ? [] : appareilsRequis(links, editedId);
  const [selectedAppareils, setSelectedAppareils] = useState<number[] | null>(null);
  const appareilsChoisis = selectedAppareils ?? initialAppareils;
  const toggleAppareil = (id: number) => setSelectedAppareils(
    appareilsChoisis.includes(id) ? appareilsChoisis.filter(x => x !== id) : [...appareilsChoisis, id],
  );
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

  const others = existing.filter(c => c.id !== editedId);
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

  // Les liens ne sont modifiés que pour une compétence propre à l'appareil : décocher « Propre à
  // l'appareil » conserve les liens existants (ignorés tant que la compétence est générale).
  const removedAppareils = propreAppareil && linksLoaded ? diffAppareils(initialAppareils, appareilsChoisis).removed : [];

  const saveMut = useMutation({
    mutationFn: async () => {
      let id: number;
      if (mode.type === 'edit') {
        await api.competence.refUpdate({ id: mode.competence.id, ordre: mode.competence.ordre, ...payload() });
        id = mode.competence.id;
      } else if (created) {
        await api.competence.refUpdate({ id: created.id, ordre: created.ordre, ...payload() });
        id = created.id;
      } else {
        const ref = await api.competence.refCreate({ ...payload(), ordre: nextOrdre });
        setCreated(ref);
        id = ref.id;
      }
      if (!propreAppareil || !linksLoaded) return;
      // Liens relus avant le diff : après un échec partiel, le cache peut ne pas être à jour.
      const fresh = await qc.fetchQuery({
        queryKey: ['appareilCompetenceLinks'],
        queryFn: () => api.appareil.competenceLinks(),
        staleTime: 0,
      });
      const { added, removed } = diffAppareils(appareilsRequis(fresh ?? [], id), appareilsChoisis);
      for (const appareilId of added) await api.appareil.competenceAdd(appareilId, id);
      for (const appareilId of removed) await api.appareil.competenceRemove(appareilId, id);
    },
    onSettled: () => invalidateCompetenceQueries(qc),
    onSuccess: () => onClose(),
    onError: (err: unknown) => setMutError(getErrorMessage(
      err,
      mode.type === 'create' && !created ? 'Impossible d\'ajouter la compétence' : 'Impossible d\'enregistrer la compétence',
    )),
  });

  const isPending = saveMut.isPending;
  const dialogRef = useRef<HTMLDivElement>(null);
  useFocusTrap(dialogRef);
  // Retirer un appareil supprime des validations : une seconde confirmation est demandée à l'enregistrement.
  const [confirmRemoval, setConfirmRemoval] = useState(false);
  const removalKey = removedAppareils.join(',');
  useEffect(() => { setConfirmRemoval(false); }, [removalKey]);

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    setAttempted(true);
    const first = (['libelle', 'dureeMois', 'alerteMois'] as const).find(k => errors[k]);
    if (first) {
      document.getElementById(`competence-${first}`)?.focus();
      return;
    }
    setMutError(null);
    if (removedAppareils.length > 0 && !confirmRemoval) {
      setConfirmRemoval(true);
      return;
    }
    saveMut.mutate();
  };

  return (
    <div className="fixed inset-0 bg-black/50 flex items-center justify-center z-50" onClick={onClose}>
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby="competence-modal-title"
        className="bg-surface rounded-xl shadow-xl w-full max-w-md p-6 space-y-4 max-h-[90vh] overflow-y-auto"
        onClick={e => e.stopPropagation()}
      >
        <h2 id="competence-modal-title" className="text-lg font-semibold">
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
                onChange={e => {
                  setPropreAppareil(e.target.checked);
                  // Compétence générale : les liens existants sont conservés tels quels, la sélection est oubliée.
                  if (!e.target.checked) setSelectedAppareils(null);
                }}
                className="w-4 h-4"
              />
              <span className="text-sm">Propre à l'appareil</span>
            </label>
            <p className="text-[11px] leading-snug text-textSoft">
              Cochée : la compétence est validée appareil par appareil. Décochée : elle est générale.
            </p>
          </Field>
          {propreAppareil && (
            <Field>
              <span className="text-sm font-medium">Appareils concernés</span>
              <p className="text-[11px] leading-snug text-textSoft">
                Cochez les appareils pour lesquels un travailleur doit avoir validé cette compétence. Elle apparaît
                dans l'onglet « Habilitation » de chaque travailleur assigné à l'un de ces appareils.
              </p>
              {appareils.length === 0 ? (
                <p className="text-[12.5px] text-textSoft">Aucun appareil enregistré.</p>
              ) : (
                <div className="max-h-40 overflow-y-auto border border-border rounded" role="group" aria-label="Appareils concernés">
                  {appareils.map(a => (
                    <label key={a.id} className="flex items-center gap-3 px-3 py-2 text-[13px] cursor-pointer hover:bg-surface2">
                      <input
                        type="checkbox"
                        checked={appareilsChoisis.includes(a.id)}
                        onChange={() => toggleAppareil(a.id)}
                        disabled={!linksLoaded}
                        className="w-4 h-4"
                      />
                      <span>{a.designation}</span>
                    </label>
                  ))}
                </div>
              )}
              {removedAppareils.length > 0 && (
                <p className="text-[12px] leading-snug text-warn" role="alert">
                  Les validations de cette compétence déjà saisies pour les travailleurs sur{' '}
                  {designationsAppareils(appareils, removedAppareils).join(', ')} seront supprimées. Cette action est
                  irréversible.
                </p>
              )}
            </Field>
          )}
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
            <Button type="submit" variant={confirmRemoval ? 'dangerGhost' : 'primary'} disabled={isPending}>
              {isPending ? 'Enregistrement…' : confirmRemoval ? 'Confirmer la suppression des validations' : mode.type === 'create' ? 'Ajouter' : 'Enregistrer'}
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
    onSuccess: () => { invalidateCompetenceQueries(qc); onClose(); },
  });

  useEffect(() => {
    const handler = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); };
    window.addEventListener('keydown', handler);
    return () => window.removeEventListener('keydown', handler);
  }, [onClose]);
  const dialogRef = useRef<HTMLDivElement>(null);
  useFocusTrap(dialogRef);

  return (
    <div className="fixed inset-0 bg-black/50 flex items-center justify-center z-50" onClick={onClose}>
      <div
        ref={dialogRef}
        role="dialog"
        aria-modal="true"
        aria-labelledby="competence-delete-title"
        className="bg-surface rounded-xl shadow-xl w-full max-w-sm p-6 space-y-4"
        onClick={e => e.stopPropagation()}
      >
        <h2 id="competence-delete-title" className="text-lg font-semibold">Supprimer la compétence ?</h2>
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
  const modalOpen = useRef(false);
  modalOpen.current = modal !== null || deleteTarget !== null;

  useEffect(() => {
    const timer = setTimeout(() => {
      setDebouncedSearch(search);
    }, 150);
    return () => clearTimeout(timer);
  }, [search]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if ((e.ctrlKey || e.metaKey) && e.key === 'n') {
        e.preventDefault();
        // Un dialogue ouvert garde sa saisie : le raccourci ne le remplace pas.
        if (!modalOpen.current) setModal({ type: 'create' });
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);

  const { data: competences = [], isLoading, error } = useQuery({
    queryKey: ['competences'],
    queryFn: () => api.competence.list(),
  });
  const { appareils, links, linksLoaded } = useAppareilsEtLiens();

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
                          {c.propre_appareil === 1 && linksLoaded && (() => {
                            const noms = designationsAppareils(appareils, appareilsRequis(links, c.id));
                            return noms.length > 0
                              ? <div className="text-textSoft text-xs mt-0.5">Appareils : {noms.join(', ')}</div>
                              : <div className="text-warn text-xs mt-0.5">Aucun appareil : exigée pour aucun travailleur</div>;
                          })()}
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
                            aria-label={`Éditer ${c.libelle}`}
                            className="inline-flex items-center gap-1.5 px-2.5 py-1.5 text-xs font-medium rounded-md border border-border hover:bg-surface2 transition-colors"
                          >
                            <Pencil size={12} />
                            Éditer
                          </button>
                          <button
                            onClick={() => setDeleteTarget(c)}
                            aria-label={`Supprimer ${c.libelle}`}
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
