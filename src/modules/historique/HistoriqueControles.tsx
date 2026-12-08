// Historique des contrôles (lot R) : page « Historique » (tous les appareils, une section
// repliable par appareil) et onglet « Historique » de la fiche appareil (`donnees`).
// CQ, VT et maintenances, de la plus récente à la plus ancienne, regroupées par
// année ; filtres par type et par période ; export PDF des entrées filtrées. Tous les rapports
// PDF joints restent accessibles, quel que soit leur âge (décision du 07/12/2026).
// Page « Historique » : lecture seule, liens vers la fiche. Onglet de la fiche : chaque entrée
// garde ses actions (modifier, supprimer, rapport PDF) grâce aux lignes existantes de la fiche
// (décision du 07/12/2026 : les autres onglets ne montrent plus que les dernières entrées).
import { useEffect, useMemo, useState, type ReactNode } from 'react';
import { Link } from 'react-router';
import { useQuery } from '@tanstack/react-query';
import { toast } from 'sonner';
import { ChevronDown, ChevronRight, FileDown } from 'lucide-react';
import { api } from '../../lib/api';
import { getErrorMessage } from '../../lib/errors';
import { formatDateFr, todayIso } from '../../lib/dates';
import {
  FILTRES_PAR_DEFAUT,
  OPTIONS_TYPE,
  anneesDisponibles,
  comptes,
  estFiltreType,
  etablissementUnique,
  filtrerSections,
  libelleFiltreType,
  parAnnee,
  sectionsHistorique,
  texteComptes,
  texteComptesLong,
  textePeriode,
  type EntreeHistorique,
  type FiltresHistorique,
  type SectionHistorique,
} from '../../lib/historique';
import { buildHistoriquePdf, historiquePdfInput, nomFichierHistorique } from '../../lib/pdf/historiquePdf';
import { versBase64 } from '../../lib/pdf/gridPdf';
import { Badge } from '../../components/ui/Badge';
import { Button } from '../../components/ui/Button';
import { FormError, Label, Select } from '../../components/ui/FormField';
import RapportPdf, { rapportDe } from '../appareils/RapportPdf';
import { EtatBadge } from '../appareils/CqEtatBadge';
import { CqDateBadge, CqDateButton } from '../appareils/CqDateAction';
import CqExterneSuppression from '../appareils/CqExterneSuppression';
import CqDetacheSuppression from '../appareils/CqDetacheSuppression';
import { LigneVerification } from '../appareils/VerificationsTechniques';
import { LignePanne, LignePreventive } from '../appareils/MaintenancesOnglet';
import { PanneModal, PreventiveModal } from '../appareils/MaintenanceModals';
import { VtGrilleModal } from '../appareils/VtGrilleModal';
import { ControleInterneRealisationModal, VerificationFormModal } from '../appareils/AppareilModals';
import { useVtInternePdf } from '../appareils/useVtInternePdf';
import type { Appareil, ControleQualite, Document, HistoriqueControles as DonneesHistorique, MaintenancePreventive, Panne, VerificationTechnique, VtInterneGrille } from '../../types/domain';
import { useEtablissementId } from '../../context/EtablissementActifContext';

/** Lignes affichées d'abord par appareil (puis « Afficher les suivantes ») : des années
 *  d'historique restent rapides à afficher, même dans le WebKit des Mac anciens. */
export const LIGNES_PAR_PAGE = 50;

function identification(a: Appareil): string {
  return [a.marque, a.modele, a.numero_serie].filter(x => (x ?? '').trim()).join(' · ');
}

function libelleAccessible(e: EntreeHistorique): string {
  return `${e.libelle} du ${e.date ? formatDateFr(e.date) : e.dateBrute || 'date inconnue'}`;
}

/** Pastille du résultat, mêmes règles que la fiche. */
function Resultat({ e }: { e: EntreeHistorique }) {
  const r = e.resultat;
  if (e.categorie === 'cq' && e.controle) {
    if (e.sousType === 'cq_interne') {
      const etat = r.kind === 'manque' ? 'manque' : r.kind === 'realise' ? 'realise' : 'clos';
      const echeance = r.kind === 'manque' ? r.echeance : e.controle.date_echeance;
      return <EtatBadge controle={{ ...e.controle, etat, echeance }} closDate={r.kind === 'manque' ? r.closDate : undefined} />;
    }
    return r.kind === 'realise'
      ? <Badge variant="ok">Réalisé</Badge>
      : <Badge variant="neutral" icon={null}>Non réalisé (ancienne saisie)</Badge>;
  }
  if (r.kind === 'grille') return <Badge variant="ok">Grille · {r.resume}</Badge>;
  if (r.kind === 'saisie_simple') return <Badge variant="ok">Réalisée</Badge>;
  return null;
}

/** Après la suppression d'une ligne de l'onglet de la fiche, le focus reste dans l'historique. */
export const ID_RESUME_HISTORIQUE = 'historique-resume';
function focusApresSuppression() {
  setTimeout(() => document.getElementById(ID_RESUME_HISTORIQUE)?.focus(), 0);
}

type Modale =
  | { kind: 'cq'; controle: ControleQualite; libelle: string; externeDate: string | null; echeance: string }
  | { kind: 'grille'; grille: VtInterneGrille; observations: string | null }
  | { kind: 'simple'; verification: VerificationTechnique }
  | { kind: 'panne'; panne: Panne }
  | { kind: 'preventive'; preventive: MaintenancePreventive }
  | null;

/** Actions d'un CQ dans l'onglet de la fiche : mêmes boutons que la carte et l'ancien bloc
 *  « Historique » (date à compléter, modifier la réalisation du cycle courant, rapport PDF). */
function ActionsCq({ e, documents, ouvrir }: { e: EntreeHistorique; documents: Document[]; ouvrir: (m: Modale) => void }) {
  const c = e.controle;
  const cq = e.cq;
  if (!c || !cq) return null;
  const modale: Modale = { kind: 'cq', controle: c, libelle: e.libelle, externeDate: cq.externeDate, echeance: cq.echeance };
  const libelle = libelleAccessible(e);
  return (
    <>
      <CqDateButton controle={c} libelle={libelle} onClick={() => ouvrir(modale)} />
      {cq.position === 'courant' && e.sousType === 'cq_interne' && (
        <Button variant="ghost" size="sm" id={`cq-interne-btn-${c.id}`} onClick={() => ouvrir(modale)} aria-label={`Modifier la réalisation : ${libelle}`}>
          Modifier
        </Button>
      )}
      {e.resultat.kind === 'realise' && <RapportPdf entite="controle_qualite" entiteId={c.id} documents={documents} libelle={libelle} />}
    </>
  );
}

function Ligne({ e, appareil, documents, exporter, exportEnCours, dansLaFiche, ouvrir }: {
  e: EntreeHistorique;
  appareil: Appareil;
  documents: Document[];
  exporter: ReturnType<typeof useVtInternePdf>['exporter'];
  exportEnCours: number | null;
  dansLaFiche: boolean;
  /** Onglet de la fiche : ouvre une modale de saisie (null : page en lecture seule). */
  ouvrir: ((m: Modale) => void) | null;
}) {
  // Onglet de la fiche : les lignes existantes de la fiche, avec toutes leurs actions.
  if (ouvrir && e.verification) {
    const v = e.verification;
    return (
      <LigneVerification
        appareil={appareil}
        verification={v}
        derniere={e.derniereDeSonType}
        grille={e.grille ?? undefined}
        documents={documents}
        exporter={exporter}
        exportEnCours={exportEnCours}
        titre={e.libelle}
        onModifier={() => ouvrir(e.grille ? { kind: 'grille', grille: e.grille, observations: v.observations } : { kind: 'simple', verification: v })}
      />
    );
  }
  if (ouvrir && e.panne) {
    const p = e.panne;
    return <LignePanne panne={p} documents={documents} titre="Panne" onModifier={() => ouvrir({ kind: 'panne', panne: p })} />;
  }
  if (ouvrir && e.preventive) {
    const p = e.preventive;
    return <LignePreventive preventive={p} documents={documents} titre={e.libelle} onModifier={() => ouvrir({ kind: 'preventive', preventive: p })} />;
  }
  if (ouvrir && e.controle && e.cq?.position === 'detache' && e.resultat.kind !== 'realise') {
    const libelle = `${e.libelle.replace(/ \(détaché\)$/, '')} non réalisé, échéance du ${formatDateFr(e.cq.echeance)}`;
    return (
      <li className={dansLaFiche ? 'py-2.5' : 'py-2.5 px-3'} data-entree={e.cle}>
        <CqDetacheSuppression controleId={e.controle.id} libelle={libelle} onDeleted={focusApresSuppression}>
          {bouton => <ContenuLigne e={e} appareil={appareil} documents={documents} exporter={exporter} exportEnCours={exportEnCours} dansLaFiche={dansLaFiche} ouvrir={ouvrir} fin={bouton} />}
        </CqDetacheSuppression>
      </li>
    );
  }
  if (ouvrir && e.controle && e.cq && e.cq.position !== 'detache' && e.sousType === 'cq_externe') {
    const cq = e.cq;
    return (
      <li className={dansLaFiche ? 'py-2.5' : 'py-2.5 px-3'} data-entree={e.cle}>
        <CqExterneSuppression externe={e.controle} internes={cq.internes} referenceSuivanteDate={cq.referenceSuivanteDate} onDeleted={focusApresSuppression}>
          {bouton => <ContenuLigne e={e} appareil={appareil} documents={documents} exporter={exporter} exportEnCours={exportEnCours} dansLaFiche={dansLaFiche} ouvrir={ouvrir} fin={bouton} />}
        </CqExterneSuppression>
      </li>
    );
  }
  return (
    <li className={dansLaFiche ? 'py-2.5' : 'py-2.5 px-3'} data-entree={e.cle}>
      <ContenuLigne e={e} appareil={appareil} documents={documents} exporter={exporter} exportEnCours={exportEnCours} dansLaFiche={dansLaFiche} ouvrir={ouvrir} />
    </li>
  );
}

function ContenuLigne({ e, appareil, documents, exporter, exportEnCours, dansLaFiche, ouvrir, fin }: {
  e: EntreeHistorique;
  appareil: Appareil;
  documents: Document[];
  exporter: ReturnType<typeof useVtInternePdf>['exporter'];
  exportEnCours: number | null;
  dansLaFiche: boolean;
  ouvrir: ((m: Modale) => void) | null;
  fin?: ReactNode;
}) {
  const libelle = libelleAccessible(e);
  const avecRapport = e.categorie !== 'cq' || e.resultat.kind === 'realise';
  return (
    // Marges plutôt que `gap` : pas de repli flex-gap à recalculer sur chaque ligne (Safari 13).
    <div className="flex flex-wrap items-center [&>*]:mr-4 [&>*]:my-0.5">
      <div className="font-mono text-[13px] w-24 shrink-0">{e.date ? formatDateFr(e.date) : e.dateBrute || '—'}</div>
      <div className="flex-1 min-w-48">
        <div className="text-[13px] font-medium">{e.libelle}</div>
        {e.intervenants && <div className="text-[12px] text-textSoft">{e.intervenants}</div>}
        {e.noteDate && <div className="text-[12px] text-textSoft">{e.noteDate}</div>}
        {e.texte && <div className="text-[12px] text-textSoft whitespace-pre-line break-words">{e.texte}</div>}
        {e.ar.map(a => (
          <div key={a.libelle} className="text-[12px] text-textSoft">À réaliser : {a.libelle} — {a.etat}</div>
        ))}
      </div>
      <Resultat e={e} />
      {e.controle && <CqDateBadge controle={e.controle} />}
      {ouvrir ? (
        <ActionsCq e={e} documents={documents} ouvrir={ouvrir} />
      ) : e.grille ? (
        <Button
          size="sm"
          variant="ghost"
          type="button"
          className="inline-flex items-center"
          disabled={exportEnCours !== null}
          onClick={() => e.grille && exporter(e.grille, appareil)}
          aria-label={`Exporter en PDF : ${libelle}`}
        >
          <FileDown size={12} className="mr-1.5" /> {exportEnCours === e.grille.verification_id ? 'Export…' : 'Exporter en PDF'}
        </Button>
      ) : avecRapport ? (
        <RapportPdf entite={e.entite} entiteId={e.entiteId} documents={documents} libelle={libelle} lectureSeule />
      ) : null}
      {!dansLaFiche && (
        // Onglet « Historique » de la fiche : il liste chaque entrée avec ses actions (les autres
        // onglets ne montrent que les dernières).
        <Link
          to={`/appareils/${appareil.id}?onglet=historique`}
          className="text-[12.5px] text-accent hover:underline"
          aria-label={`Ouvrir la fiche ${appareil.designation}, onglet Historique : ${libelle}`}
        >
          Fiche
        </Link>
      )}
      {fin}
    </div>
  );
}

function Entrees({ section, documents, dansLaFiche, ouvrir = null }: {
  section: SectionHistorique;
  documents: Document[];
  dansLaFiche: boolean;
  ouvrir?: ((m: Modale) => void) | null;
}) {
  const { exporter, enCours } = useVtInternePdf();
  const [limite, setLimite] = useState(LIGNES_PAR_PAGE);
  const affichees = useMemo(() => parAnnee(section.entrees.slice(0, limite)), [section.entrees, limite]);
  if (section.entrees.length === 0) {
    return <p className="px-3 py-2 text-[13px] text-textSoft">Aucun contrôle ni maintenance enregistré pour cet appareil.</p>;
  }
  const reste = section.entrees.length - limite;
  return (
    <div className="space-y-3">
      {affichees.map(g => {
        const titre = g.annee === null ? 'Date illisible' : String(g.annee);
        return (
          <div key={titre}>
            <h3 className="px-3 pt-1 text-[12.5px] font-semibold text-textMuted">{titre}</h3>
            <ul className={dansLaFiche ? 'divide-y divide-border px-3' : 'divide-y divide-border'} aria-label={`${section.appareil.designation} : ${titre}`}>
              {g.entrees.map(e => (
                <Ligne key={e.cle} e={e} appareil={section.appareil} documents={documents} exporter={exporter} exportEnCours={enCours} dansLaFiche={dansLaFiche} ouvrir={ouvrir} />
              ))}
            </ul>
          </div>
        );
      })}
      {reste > 0 && (
        <div className="px-3">
          <Button
            size="sm"
            variant="ghost"
            type="button"
            onClick={() => setLimite(l => l + LIGNES_PAR_PAGE)}
            aria-label={`Afficher les entrées suivantes de ${section.appareil.designation} (${reste} restantes)`}
          >
            Afficher les suivantes ({reste} {reste > 1 ? 'restantes' : 'restante'})
          </Button>
        </div>
      )}
    </div>
  );
}

function Section({ section, documents, ouvert, basculer }: {
  section: SectionHistorique;
  documents: Document[];
  ouvert: boolean;
  basculer: () => void;
}) {
  const a = section.appareil;
  const c = comptes(section.entrees);
  const panneau = `historique-panneau-${a.id}`;
  const ident = identification(a);
  return (
    <section id={`historique-appareil-${a.id}`} className="rounded-lg border border-border bg-surface" aria-label={`Historique : ${a.designation}`}>
      <div className="flex flex-wrap items-center gap-x-3 gap-y-1 px-3 py-2.5">
        <h2 className="flex-1 min-w-0 m-0 text-[14px]">
          <button
            type="button"
            className="inline-flex items-center gap-1.5 text-left font-semibold hover:text-accent"
            aria-expanded={ouvert}
            aria-controls={ouvert ? panneau : undefined}
            onClick={basculer}
          >
            {ouvert ? <ChevronDown size={15} aria-hidden="true" /> : <ChevronRight size={15} aria-hidden="true" />}
            <span>{a.designation}</span>
            <span className="sr-only">, {texteComptesLong(c)}</span>
          </button>
          {ident && <span className="block pl-6 text-[12px] font-normal font-mono text-textSoft">{ident}</span>}
        </h2>
        <span className="text-[12.5px] text-textMuted" aria-hidden="true">{texteComptes(c)}</span>
        <Link to={`/appareils/${a.id}`} className="text-[12.5px] text-accent hover:underline" aria-label={`Ouvrir la fiche ${a.designation}`}>
          Ouvrir la fiche
        </Link>
      </div>
      {ouvert && (
        <div id={panneau} className="border-t border-border py-2">
          <Entrees section={section} documents={documents} dansLaFiche={false} />
        </div>
      )}
    </section>
  );
}

function Filtres({ filtres, setFiltres, annees, appareils, appareilFiltre, setAppareilFiltre, actions }: {
  filtres: FiltresHistorique;
  setFiltres: (f: FiltresHistorique) => void;
  annees: number[];
  /** null : onglet de la fiche (pas de choix d'appareil). */
  appareils: Appareil[] | null;
  appareilFiltre: number | null;
  setAppareilFiltre: (id: number | null) => void;
  actions: ReactNode;
}) {
  const choixAnnee = (v: string) => (v === '' ? null : Number(v));
  const croissantes = [...annees].sort((a, b) => a - b);
  return (
    <div role="group" aria-label="Filtres de l'historique" className="flex flex-wrap items-end gap-3">
      <div className="flex flex-col gap-1">
        <Label htmlFor="historique-type">Type</Label>
        <Select
          id="historique-type"
          className="w-64"
          value={filtres.type}
          onChange={e => setFiltres({ ...filtres, type: estFiltreType(e.target.value) ? e.target.value : 'tous' })}
        >
          {OPTIONS_TYPE.map(g => (g.groupe
            ? <optgroup key={g.groupe} label={g.groupe}>{g.options.map(o => <option key={o.value} value={o.value}>{o.label}</option>)}</optgroup>
            : g.options.map(o => <option key={o.value} value={o.value}>{o.label}</option>)))}
        </Select>
      </div>
      <div className="flex flex-col gap-1">
        <Label htmlFor="historique-annee-min">De l'année</Label>
        <Select
          id="historique-annee-min"
          className="w-28"
          value={filtres.anneeMin ?? ''}
          onChange={e => {
            const min = choixAnnee(e.target.value);
            setFiltres({ ...filtres, anneeMin: min, anneeMax: min !== null && filtres.anneeMax !== null && filtres.anneeMax < min ? min : filtres.anneeMax });
          }}
        >
          <option value="">Début</option>
          {croissantes.map(a => <option key={a} value={a}>{a}</option>)}
        </Select>
      </div>
      <div className="flex flex-col gap-1">
        <Label htmlFor="historique-annee-max">À l'année</Label>
        <Select
          id="historique-annee-max"
          className="w-28"
          value={filtres.anneeMax ?? ''}
          onChange={e => {
            const max = choixAnnee(e.target.value);
            setFiltres({ ...filtres, anneeMax: max, anneeMin: max !== null && filtres.anneeMin !== null && filtres.anneeMin > max ? max : filtres.anneeMin });
          }}
        >
          <option value="">Fin</option>
          {annees.map(a => <option key={a} value={a}>{a}</option>)}
        </Select>
      </div>
      {appareils && (
        <div className="flex flex-col gap-1">
          <Label htmlFor="historique-appareil">Appareil</Label>
          <Select
            id="historique-appareil"
            className="w-64"
            value={appareilFiltre ?? ''}
            onChange={e => setAppareilFiltre(e.target.value === '' ? null : Number(e.target.value))}
          >
            <option value="">Tous les appareils</option>
            {appareils.map(a => <option key={a.id} value={a.id}>{a.designation}</option>)}
          </Select>
        </div>
      )}
      <div className="flex flex-wrap items-center gap-2 ml-auto">{actions}</div>
    </div>
  );
}

/** Contenu de l'export : rapport joint ou non, tel qu'il apparaît dans l'application. */
function etatRapport(documents: Document[]) {
  return (e: EntreeHistorique): string => {
    if (e.grille) return 'Grille (export à part)';
    if (e.categorie === 'cq' && e.resultat.kind !== 'realise') return '—';
    return rapportDe(documents, e.entite, e.entiteId) ? 'Joint' : 'Non joint';
  };
}

export default function HistoriqueControles({ donnees, ouvrirInitial = null }: {
  /** Onglet de la fiche : données de CET appareil, déjà chargées par la fiche (et rafraîchies
   *  par chaque saisie), sans section repliable, lignes modifiables. Absent : page. */
  donnees?: DonneesHistorique;
  /** Page : section ouverte au chargement (lien depuis la fiche). */
  ouvrirInitial?: number | null;
}) {
  const etablissementId = useEtablissementId();
  const dansLaFiche = donnees !== undefined;
  const requete = useQuery({
    queryKey: ['historique', 'tous', etablissementId],
    queryFn: () => api.historique.get(etablissementId, null),
    // Toujours relu à l'affichage : l'historique suit les saisies faites ailleurs.
    staleTime: 0,
    refetchOnMount: 'always',
    enabled: !dansLaFiche,
  });
  const data = donnees ?? requete.data;
  const isLoading = !dansLaFiche && requete.isLoading;
  const error = requete.error;
  const [modale, setModale] = useState<Modale>(null);
  const [filtres, setFiltres] = useState<FiltresHistorique>(FILTRES_PAR_DEFAUT);
  const [appareilFiltre, setAppareilFiltre] = useState<number | null>(null);
  /** Choix explicites d'ouverture / fermeture (sinon : replié, sauf appareil seul). */
  const [ouverts, setOuverts] = useState<Map<number, boolean>>(() => new Map(ouvrirInitial !== null ? [[ouvrirInitial, true]] : []));
  const [exportEnCours, setExportEnCours] = useState(false);

  const toutes = useMemo(() => (data ? sectionsHistorique(data) : []), [data]);
  const annees = useMemo(() => anneesDisponibles(toutes), [toutes]);
  const visibles = useMemo(
    () => filtrerSections(appareilFiltre === null ? toutes : toutes.filter(s => s.appareil.id === appareilFiltre), filtres),
    [toutes, filtres, appareilFiltre],
  );
  const documents = data?.documents ?? [];
  const nombreEntrees = visibles.reduce((n, s) => n + s.entrees.length, 0);
  const filtre = filtres.type !== 'tous' || filtres.anneeMin !== null || filtres.anneeMax !== null || appareilFiltre !== null;

  useEffect(() => {
    if (ouvrirInitial === null || !data) return;
    const el = document.getElementById(`historique-appareil-${ouvrirInitial}`);
    el?.scrollIntoView?.();
  }, [ouvrirInitial, data]);

  const estOuvert = (id: number) => ouverts.get(id) ?? visibles.length === 1;
  const basculer = (id: number) => setOuverts(m => new Map(m).set(id, !estOuvert(id)));
  const toutOuvrir = (v: boolean) => setOuverts(new Map(visibles.map(s => [s.appareil.id, v])));
  const reinitialiser = () => {
    setFiltres(FILTRES_PAR_DEFAUT);
    setAppareilFiltre(null);
  };

  const exporterPdf = async () => {
    if (exportEnCours || !data) return;
    setExportEnCours(true);
    try {
      // En-tête : l'établissement des appareils exportés, seulement s'il est unique.
      const etabId = etablissementUnique(visibles);
      const etablissement = etabId === null ? null : await api.etablissement.get(etabId).catch(() => null);
      const appareilChoisi = dansLaFiche ? data.appareils[0] : toutes.find(s => s.appareil.id === appareilFiltre)?.appareil;
      const jour = todayIso();
      const infos = [
        `Type : ${libelleFiltreType(filtres.type)} · Période : ${textePeriode(filtres)} · Appareil : ${appareilChoisi?.designation ?? 'tous les appareils'}`,
        `Édité le ${formatDateFr(jour)} · ${nombreEntrees} ${nombreEntrees > 1 ? 'entrées' : 'entrée'} · les rapports PDF joints restent dans l'application`,
      ];
      const octets = buildHistoriquePdf(historiquePdfInput(etablissement?.denomination, visibles, infos, etatRapport(documents)));
      const enregistre = await api.historique.pdfEnregistrer({
        nomFichier: nomFichierHistorique(jour, appareilChoisi?.designation ?? null),
        fileB64: versBase64(octets),
      });
      if (enregistre) toast.success('PDF enregistré');
    } catch (err) {
      toast.error(getErrorMessage(err, "Impossible d'exporter l'historique en PDF"));
    } finally {
      setExportEnCours(false);
    }
  };

  if (isLoading) return <p className="text-[13px] text-textSoft">Chargement de l'historique…</p>;
  // Échec d'un rafraîchissement : les données déjà affichées restent (erreur seulement sans données).
  if (!data) return <FormError>{getErrorMessage(error, "Impossible de charger l'historique des contrôles")}</FormError>;

  if (!dansLaFiche && data.appareils.length === 0) {
    return (
      <p className="text-[13px] text-textSoft" data-testid="historique-vide">
        Aucun appareil enregistré. Ajoutez un appareil depuis la page « Appareils » : ses contrôles et maintenances apparaîtront ici.
      </p>
    );
  }

  const actions = (
    <>
      {!dansLaFiche && visibles.length > 1 && (
        <>
          <Button size="sm" variant="ghost" type="button" onClick={() => toutOuvrir(true)}>Tout déplier</Button>
          <Button size="sm" variant="ghost" type="button" onClick={() => toutOuvrir(false)}>Tout replier</Button>
        </>
      )}
      <Button
        size="sm"
        variant="primary"
        type="button"
        className="inline-flex items-center gap-1.5"
        disabled={exportEnCours || nombreEntrees === 0}
        onClick={exporterPdf}
      >
        <FileDown size={13} /> {exportEnCours ? 'Export…' : 'Exporter en PDF'}
      </Button>
    </>
  );

  return (
    <div className="space-y-4">
      <Filtres
        filtres={filtres}
        setFiltres={setFiltres}
        annees={annees}
        appareils={dansLaFiche ? null : toutes.map(t => t.appareil)}
        appareilFiltre={appareilFiltre}
        setAppareilFiltre={setAppareilFiltre}
        actions={actions}
      />
      <div className="flex flex-wrap items-center justify-between gap-2">
        <p id={ID_RESUME_HISTORIQUE} tabIndex={-1} className="text-[12.5px] text-textMuted" aria-live="polite" data-testid="historique-resume">
          {nombreEntrees} {nombreEntrees > 1 ? 'entrées' : 'entrée'}
          {!dansLaFiche && ` · ${visibles.length} ${visibles.length > 1 ? 'appareils' : 'appareil'}`}
          {filtre && ' (filtres appliqués)'}
        </p>
        {dansLaFiche && data.appareils[0] && (
          <Link to={`/historique?ouvrir=${data.appareils[0].id}`} className="text-[12.5px] text-accent hover:underline" data-testid="lien-historique-global">
            Voir l'historique de tous les appareils
          </Link>
        )}
      </div>
      {visibles.length === 0 || (dansLaFiche && nombreEntrees === 0 && filtre) ? (
        <div className="text-[13px] text-textSoft space-y-2" data-testid="historique-aucun-resultat">
          <p>Aucune entrée ne correspond aux filtres.</p>
          <Button size="sm" variant="ghost" type="button" onClick={reinitialiser}>Réinitialiser les filtres</Button>
        </div>
      ) : dansLaFiche ? (
        visibles[0] && <Entrees section={visibles[0]} documents={documents} dansLaFiche ouvrir={setModale} />
      ) : (
        <div className="space-y-2.5">
          {visibles.map(s => (
            <Section key={s.appareil.id} section={s} documents={documents} ouvert={estOuvert(s.appareil.id)} basculer={() => basculer(s.appareil.id)} />
          ))}
        </div>
      )}
      {dansLaFiche && data.appareils[0] && <Modales modale={modale} appareil={data.appareils[0]} fermer={() => setModale(null)} />}
    </div>
  );
}

/** Modales de saisie de l'onglet de la fiche (les mêmes que les cartes). */
function Modales({ modale, appareil, fermer }: { modale: Modale; appareil: Appareil; fermer: () => void }) {
  if (!modale) return null;
  switch (modale.kind) {
    case 'cq':
      return (
        <ControleInterneRealisationModal
          controle={modale.controle}
          libelle={modale.libelle}
          externeDate={modale.externeDate}
          echeance={modale.echeance}
          onClose={() => {
            const id = modale.controle.id;
            fermer();
            setTimeout(() => (document.getElementById(`cq-interne-btn-${id}`) ?? document.getElementById(`cq-date-btn-${id}`))?.focus(), 0);
          }}
        />
      );
    case 'grille':
      return <VtGrilleModal appareil={appareil} grille={modale.grille} observations={modale.observations} onClose={fermer} />;
    case 'simple':
      return <VerificationFormModal appareilId={appareil.id} type={modale.verification.type_ === 'triennale_externe' ? 'triennale_externe' : 'annuelle_interne'} verification={modale.verification} onClose={fermer} />;
    case 'panne':
      return <PanneModal appareilId={appareil.id} panne={modale.panne} onClose={fermer} />;
    case 'preventive':
      return <PreventiveModal appareilId={appareil.id} preventive={modale.preventive} onClose={fermer} />;
  }
}
