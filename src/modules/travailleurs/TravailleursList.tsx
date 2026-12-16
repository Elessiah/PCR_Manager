import { useState, useMemo, useEffect } from 'react';
import { useQuery, useQueries, useMutation, useQueryClient } from '@tanstack/react-query';
import { useNavigate } from 'react-router';
import { api } from '../../lib/api';
import { fonctionLabel } from '../../lib/labels';
import { Badge } from '../../components/ui/Badge';
import { PageHead } from '../../components/ui/PageHead';
import { Table, THead, TBody, TR, TH, TD } from '../../components/ui/Table';
import { Card } from '../../components/ui/Card';
import { Button } from '../../components/ui/Button';
import { FormError } from '../../components/ui/FormField';
import { getErrorMessage } from '../../lib/errors';
import { useClicFond } from '../../hooks/useClicFond';
import TravailleurFormFields from './TravailleurFormFields';
import { CREATE_FIELDS, emptyTravailleurValues, normalizeTravailleur, useTravailleurForm } from './travailleurForm';
import { Plus, Search, ChevronRight, FileSpreadsheet, Download } from 'lucide-react';
import { toast } from 'sonner';
import { useEtablissementId } from '../../context/EtablissementActifContext';
import ImportExcelModal from './ImportExcelModal';
import type { ApercuImportTravailleurs } from '../../types/domain';

type HabilitationFilter = 'tous' | 'validee' | 'partielle' | 'non_validee';

function Avatar({ name, size = 28 }: { name: string; size?: number }) {
  const initials = name.split(' ').map(w => w[0]).filter(Boolean).slice(0, 2).join('').toUpperCase();
  const hue = name.split('').reduce((acc, c) => acc + c.charCodeAt(0), 0) % 360;
  return (
    <span
      className="inline-grid place-items-center rounded-full font-bold flex-shrink-0"
      style={{ width: size, height: size, background: `oklch(0.92 0.04 ${hue})`, color: `oklch(0.45 0.15 ${hue})`, fontSize: size * 0.4 }}
      data-testid={`avatar-${name}`}
    >{initials}</span>
  );
}

export default function TravailleursList() {
  const etablissementId = useEtablissementId();
  const navigate = useNavigate();
  const [q, setQ] = useState('');
  const [filter, setFilter] = useState<HabilitationFilter>('tous');
  const [showAdd, setShowAdd] = useState(false);
  const [apercuImport, setApercuImport] = useState<ApercuImportTravailleurs | null>(null);
  const [erreurImport, setErreurImport] = useState<string | null>(null);

  // Import depuis Excel (lot V) : l'application lit et analyse le fichier, rien n'est écrit.
  const analyse = useMutation({
    mutationFn: () => api.travailleur.importExcelAnalyser(etablissementId),
    onMutate: () => setErreurImport(null),
    onSuccess: (apercu) => { if (apercu) setApercuImport(apercu); },
    onError: (err: unknown) => setErreurImport(getErrorMessage(err, 'Impossible de lire le fichier Excel')),
  });
  const modele = useMutation({
    mutationFn: () => api.travailleur.importExcelModele(),
    onMutate: () => setErreurImport(null),
    onSuccess: (enregistre) => { if (enregistre) toast.success('Modèle Excel enregistré.'); },
    onError: (err: unknown) => setErreurImport(getErrorMessage(err, 'Impossible d\'enregistrer le modèle')),
  });

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.ctrlKey && e.key === 'n') {
        e.preventDefault();
        setShowAdd(true);
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  }, []);
  const { data: travailleurs = [] } = useQuery({
    queryKey: ['travailleurs', etablissementId],
    queryFn: () => api.travailleur.list(etablissementId),
  });

  const habilitationQueries = useQueries({
    queries: travailleurs.map(t => ({
      queryKey: ['habilitation', t.id],
      queryFn: () => api.habilitation.compute(t.id),
      staleTime: 60_000,
    })),
  });

  const habilitations = useMemo(() => {
    const map: Record<number, string> = {};
    travailleurs.forEach((t, i) => {
      map[t.id] = habilitationQueries[i]?.data?.statut ?? 'non_validee';
    });
    return map;
  }, [travailleurs, habilitationQueries]);

  const filters = [
    { value: 'tous' as const, label: 'Tous', count: travailleurs.length },
    { value: 'validee' as const, label: 'Validée', count: Object.values(habilitations).filter(v => v === 'validee').length },
    { value: 'partielle' as const, label: 'Partielle', count: Object.values(habilitations).filter(v => v === 'partielle').length },
    { value: 'non_validee' as const, label: 'Non validée', count: Object.values(habilitations).filter(v => v === 'non_validee').length },
  ];

  const filtered = useMemo(() => travailleurs.filter(t => {
    const matchSearch = !q || [t.nom, t.prenom, t.fonction].some(x => x?.toLowerCase().includes(q.toLowerCase()));
    const matchStatus = filter === 'tous' || habilitations[t.id] === filter;
    return matchSearch && matchStatus;
  }), [travailleurs, q, filter, habilitations]);

  const habToVariant = (s: string) => s === 'validee' ? 'ok' : s === 'partielle' ? 'warn' : 'danger';
  const habToLabel = (s: string) => s === 'validee' ? 'Validée' : s === 'partielle' ? 'Partielle' : 'Non validée';

  return (
    <div className="space-y-4">
      <PageHead
        title="Travailleurs"
        sub={`${travailleurs.length} personnes suivies`}
        actions={<>
          <Button variant="ghost" onClick={() => modele.mutate()} disabled={modele.isPending}
            title="Enregistrer un classeur Excel vide au format attendu par l'import"
            className="inline-flex items-center gap-2 whitespace-nowrap" data-testid="travailleurs-modele-excel">
            <Download size={14}/> Télécharger le modèle
          </Button>
          <Button variant="default" onClick={() => analyse.mutate()} disabled={analyse.isPending}
            className="inline-flex items-center gap-2 whitespace-nowrap" data-testid="travailleurs-import-excel">
            <FileSpreadsheet size={14}/> {analyse.isPending ? 'Analyse du fichier…' : 'Importer depuis Excel'}
          </Button>
          <Button variant="primary" onClick={() => setShowAdd(true)} title="Ajouter un travailleur (CTRL+N)" className="inline-flex items-center gap-2 whitespace-nowrap"><Plus size={14}/> Ajouter un travailleur</Button>
        </>}
      />
      <FormError>{erreurImport}</FormError>

      <div className="flex items-center gap-2.5">
        <div className="flex items-center gap-2 bg-surface border border-border rounded px-2.5 py-1.5 w-[340px]">
          <Search size={14} className="text-textSoft"/>
          <input type="text" autoComplete="off" placeholder="Rechercher par nom, prénom, fonction…" value={q} onChange={e => setQ(e.target.value)} className="bg-transparent border-0 outline-0 flex-1 text-[13px] placeholder:text-textSoft"/>
        </div>
        <div className="inline-flex bg-surface2 border border-border rounded p-[3px] gap-[2px]">
          {filters.map(f => (
            <button key={f.value} onClick={() => setFilter(f.value)}
              className={`border-0 px-[11px] py-[5px] font-semibold text-[12.5px] rounded-sm ${
                filter === f.value ? 'bg-surface text-text shadow-sm' : 'bg-transparent text-textMuted'
              }`}
              data-testid={`filter-pill-${f.value}`}>
              {f.label} <span className="font-mono text-[11.5px] opacity-60 ml-1.5">{f.count}</span>
            </button>
          ))}
        </div>
        <div className="flex-1"/>
        <span className="text-textSoft font-mono text-[12.5px]">{filtered.length} résultats</span>
      </div>

      <Card className="p-0 overflow-hidden">
        <Table>
          <THead>
            <TR>
              <TH>Nom</TH>
              <TH>Prénom</TH>
              <TH>Fonction</TH>
              <TH>Catégorie</TH>
              <TH>Habilitation</TH>
              <TH className="w-12"/>
            </TR>
          </THead>
          <TBody>
            {filtered.map(t => {
              const hab = habilitations[t.id];
              return (
                <TR key={t.id} className="cursor-pointer" onClick={() => navigate(`/travailleurs/${t.id}`)}>
                  <TD>
                    <div className="flex items-center gap-2">
                      <Avatar name={`${t.prenom} ${t.nom}`} size={28}/>
                      <span className="font-semibold uppercase">{t.nom}</span>
                    </div>
                  </TD>
                  <TD>{t.prenom}</TD>
                  <TD className="text-textMuted">{fonctionLabel(t.fonction)}</TD>
                  <TD><Badge variant="neutral" icon={null}>Cat. {t.categorie_reglementaire ?? '—'}</Badge></TD>
                  <TD><Badge variant={habToVariant(hab)}>{habToLabel(hab)}</Badge></TD>
                  <TD className="text-right"><ChevronRight size={14} className="text-textSoft"/></TD>
                </TR>
              );
            })}
          </TBody>
        </Table>
      </Card>

      {showAdd && <AddTravailleurModal onClose={() => setShowAdd(false)} />}
      {apercuImport && <ImportExcelModal apercu={apercuImport} onClose={() => setApercuImport(null)} />}
    </div>
  );
}

function AddTravailleurModal({ onClose }: { onClose: () => void }) {
  const etablissementId = useEtablissementId();
  const qc = useQueryClient();
  const form = useTravailleurForm(emptyTravailleurValues(), CREATE_FIELDS);
  const [mutationError, setMutationError] = useState<string | null>(null);

  useEffect(() => {
    const handler = (e: KeyboardEvent) => { if (e.key === 'Escape') onClose(); };
    window.addEventListener('keydown', handler);
    return () => window.removeEventListener('keydown', handler);
  }, [onClose]);

  const { mutate, isPending } = useMutation({
    mutationFn: (input: ReturnType<typeof normalizeTravailleur>) =>
      api.travailleur.create({ etablissementId, ...input }),
    onSuccess: () => {
      qc.invalidateQueries({ queryKey: ['travailleurs'] });
      onClose();
    },
    onError: (err: unknown) => {
      setMutationError(getErrorMessage(err, 'Impossible de créer le travailleur'));
    },
  });

  // Fond : ne ferme que pour un vrai clic à côté (ni barre de défilement, ni sélection relâchée).
  const fond = useClicFond(onClose);

  const handleSubmit = (e: React.FormEvent) => {
    e.preventDefault();
    if (isPending || !form.checkBeforeSubmit()) return;
    setMutationError(null);
    mutate(normalizeTravailleur(form.values));
  };

  return (
    <div ref={fond.fondRef} style={{ marginTop: 0 }} className="fixed inset-0 bg-black/50 flex items-center justify-center z-50 overflow-y-auto py-8" onMouseDown={fond.onMouseDown} onClick={fond.onClick}>
      <div
        role="dialog" aria-modal="true" aria-labelledby="ajout-travailleur-titre"
        className="bg-surface border border-border rounded-lg shadow-lg w-full max-w-md p-6 m-auto"
        onClick={(e) => e.stopPropagation()}
      >
        <h2 id="ajout-travailleur-titre" className="text-lg font-semibold mb-1">Ajouter un travailleur</h2>
        <p className="text-xs text-textSoft mb-4">
          Les champs marqués <span className="text-danger">*</span> sont obligatoires. Les autres informations
          (n° de sécurité sociale, RPPS, dosimétrie…) pourront être complétées depuis la fiche.
        </p>

        <form noValidate onSubmit={handleSubmit} className="space-y-4">
          <TravailleurFormFields
            values={form.values}
            errors={form.errors}
            setField={form.setField}
            touch={form.touch}
            fields={CREATE_FIELDS}
            autoFocus
          />

          <FormError>{mutationError}</FormError>

          <div className="flex gap-3 justify-end pt-4">
            <Button variant="ghost" type="button" onClick={onClose}>
              Annuler
            </Button>
            <Button variant="primary" type="submit" disabled={isPending}>
              {isPending ? 'Enregistrement…' : 'Ajouter'}
            </Button>
          </div>
        </form>
      </div>
    </div>
  );
}
