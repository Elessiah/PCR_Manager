import { useRef, useEffect, useState, useMemo } from 'react';
import { Bell } from 'lucide-react';
import { useLocation, useParams, useNavigate } from 'react-router';
import { demanderNavigation } from '../ui/EditionSection';
import { useQuery, useQueries } from '@tanstack/react-query';
import { api } from '../../lib/api';
import { statusFromDate } from '../../lib/status';
import { formatDateFr } from '../../lib/dates';
import { habilitationDeadlines } from '../../lib/deadlines';
import { useAppareilsEcheances } from '../../lib/appareilEcheances';
import { etablissementEcheances } from '../../lib/etablissementEcheances';
import { useTodayIso } from '../../hooks/useMidnightRefresh';
import { nomEtablissement } from './EtablissementSelecteur';
import { useEtablissementId } from '../../context/EtablissementActifContext';
import type { Etablissement, Travailleur, Appareil, Habilitation } from '../../types/domain';

export default function Topbar() {
  const location = useLocation();
  const params = useParams();
  const navigate = useNavigate();
  const etablissementId = useEtablissementId();

  const { data: etablissement } = useQuery<Etablissement>({
    queryKey: ['etablissement', etablissementId],
    queryFn: () => api.etablissement.get(etablissementId),
    staleTime: 60_000,
  });

  const { data: appareilsData } = useQuery<Appareil[]>({
    queryKey: ['appareils', etablissementId],
    queryFn: () => api.appareil.list(etablissementId),
    staleTime: 60_000,
  });
  const appareils = useMemo(() => (Array.isArray(appareilsData) ? appareilsData : []), [appareilsData]);

  const { data: travailleurs = [] } = useQuery<Travailleur[]>({
    queryKey: ['travailleurs', etablissementId],
    queryFn: () => api.travailleur.list(etablissementId),
    staleTime: 60_000,
  });

  const habilitationQueries = useQueries({
    queries: travailleurs.map((t) => ({
      queryKey: ['habilitation', 'raw', t.id],
      queryFn: () => api.habilitation.getForTravailleur(t.id),
    })),
  });

  // For detail pages, fetch the specific entity
  const { data: travailleur } = useQuery<Travailleur>({
    queryKey: ['travailleur', params.id],
    queryFn: () => api.travailleur.get(Number(params.id)),
    enabled: location.pathname.startsWith('/travailleurs/') && !!params.id,
    staleTime: 60_000,
  });

  const { data: appareil } = useQuery<Appareil>({
    queryKey: ['appareil', params.id],
    queryFn: () => api.appareil.get(Number(params.id)),
    enabled: location.pathname.startsWith('/appareils/') && !!params.id,
    staleTime: 60_000,
  });

  // Date du jour : recalcule les échéances échues à minuit.
  const jour = useTodayIso();
  const echeancesAppareils = useAppareilsEcheances(appareils, jour);
  const [panelOpen, setPanelOpen] = useState(false);
  const bellRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);

  const retardActions = useMemo(() => {
    const items: { label: string; detail: string; path: string }[] = [];

    // Appareils (lot H) : VT et CQ échus. Les éléments « À réaliser » et les rapports manquants
    // n'ont pas d'échéance : jamais dans la cloche (décision de l'utilisateur).
    appareils.forEach((a) => {
      (echeancesAppareils.get(a.id) ?? []).forEach((e) => {
        if (e.kind === 'ar' || e.kind === 'rapport_manquant' || e.status !== 'en_retard' || !e.deadline) return;
        items.push({
          label: `${e.libelle} — ${a.designation}`,
          detail: `Échue le ${formatDateFr(e.deadline)}`,
          path: `/appareils/${a.id}?onglet=controles`,
        });
      });
    });

    const habMap = new Map<number, Habilitation>();
    habilitationQueries.forEach((q, idx) => {
      if (q.data && travailleurs[idx]) {
        habMap.set(travailleurs[idx].id, q.data);
      }
    });

    travailleurs.forEach((t) => {
      const hab = habMap.get(t.id);
      if (!hab) return;
      const name = `${t.prenom} ${t.nom}`;
      const dl = habilitationDeadlines(hab);
      const habItems: { label: string; deadline: string | null }[] = [
        { label: `Formation radioprotection — ${name}`, deadline: dl.formationRpTravailleurs },
        { label: `Formation RP patients — ${name}`, deadline: dl.formationRpPatients },
        { label: `Visite médicale — ${name}`, deadline: dl.visiteMedicale },
      ];
      habItems.forEach(({ label, deadline }) => {
        if (deadline && statusFromDate(deadline) === 'en_retard') {
          items.push({ label, detail: `Échue le ${formatDateFr(deadline)}`, path: `/travailleurs/${t.id}` });
        }
      });
    });

    // Formation aux appareils (lot G) : sans échéance, jamais dans la cloche (décision de
    // l'utilisateur).

    // Établissement : numéro d'enregistrement / inventaire IRSN échus.
    etablissementEcheances(etablissement).forEach((e) => {
      if (e.status === 'en_retard') {
        items.push({ label: `${e.libelle} — établissement`, detail: `Échu le ${formatDateFr(e.deadline)}`, path: '/etablissement' });
      }
    });

    return items;
  }, [appareils, echeancesAppareils, travailleurs, habilitationQueries, etablissement, jour]); // eslint-disable-line react-hooks/exhaustive-deps

  const count = retardActions.length;

  useEffect(() => {
    const handler = (e: MouseEvent) => {
      if (
        panelRef.current && !panelRef.current.contains(e.target as Node) &&
        bellRef.current && !bellRef.current.contains(e.target as Node)
      ) {
        setPanelOpen(false);
      }
    };
    if (panelOpen) document.addEventListener('mousedown', handler);
    return () => document.removeEventListener('mousedown', handler);
  }, [panelOpen]);

  const getPageLabel = (): string => {
    const pathname = location.pathname;

    if (pathname === '/') return 'Tableau de bord';
    if (pathname === '/etablissement') return 'Établissement';
    if (pathname === '/travailleurs') return 'Travailleurs';
    if (pathname.startsWith('/travailleurs/') && travailleur) {
      return `${travailleur.prenom} ${travailleur.nom}`;
    }
    if (pathname === '/appareils') return 'Appareils';
    if (pathname.startsWith('/appareils/') && appareil) {
      return appareil.designation;
    }
    if (pathname === '/actions') return 'Actions';
    if (pathname === '/evaluations') return 'Évaluations';
    if (pathname.startsWith('/evaluations/')) return 'Évaluation des compétences';

    return 'PCR Manager';
  };

  // `shrink-0` : dans la colonne flex défilante de AppShell, une page longue comprimait l'en-tête
  // (56 px → 37 px dans Chromium, davantage dans le WebKit de macOS Catalina, où le chemin et la
  // cloche, centrés, débordaient au-dessus et étaient rognés sous la barre de la fenêtre, lot M).
  return (
    <header className="sticky top-0 z-10 h-14 shrink-0 bg-surface border-b border-border flex items-center gap-4 px-6">
      {/* Breadcrumb */}
      <div className="flex items-center gap-2 text-[13px] text-textSoft min-w-0">
        <span className="truncate min-w-0" title={etablissement ? nomEtablissement(etablissement) : undefined} data-testid="topbar-etablissement">
          {etablissement ? nomEtablissement(etablissement) : 'PCR Manager'}
        </span>
        <span className="opacity-50 shrink-0" aria-hidden="true">›</span>
        <span className="text-text font-semibold shrink-0">{getPageLabel()}</span>
      </div>

      {/* Spacer */}
      <div className="flex-1" />

      {/* Notification bell */}
      <div className="relative">
        <button
          ref={bellRef}
          onClick={() => setPanelOpen((o) => !o)}
          className="relative w-9 h-9 rounded grid place-items-center text-textSoft hover:bg-surface2 hover:text-text transition-colors"
        >
          <Bell size={16} />
          {count > 0 && (
            <span className="absolute -top-1 -right-1 min-w-[16px] h-4 rounded-full bg-danger text-white text-[9px] flex items-center justify-center px-1 border-2 border-white">
              {count}
            </span>
          )}
        </button>

        {panelOpen && (
          <div
            ref={panelRef}
            className="absolute right-0 top-full mt-2 w-72 bg-surface border border-border rounded-lg shadow-lg z-50 overflow-hidden"
          >
            <div className="px-4 py-2.5 border-b border-border">
              <span className="text-[13px] font-semibold text-text">Actions en retard</span>
            </div>
            {retardActions.length === 0 ? (
              <p className="px-4 py-4 text-[13px] text-textSoft text-center">Aucune action en retard</p>
            ) : (
              <div className="max-h-80 overflow-y-auto">
                {retardActions.map((action, i) => (
                  <button
                    key={i}
                    onClick={() => { if (demanderNavigation(action.path)) navigate(action.path); setPanelOpen(false); }}
                    className="w-full text-left px-4 py-3 hover:bg-surface2 border-b border-border last:border-b-0 transition-colors"
                  >
                    <div className="text-[13px] font-medium text-text">{action.label}</div>
                    <div className="text-[11px] text-danger mt-0.5">{action.detail}</div>
                  </button>
                ))}
              </div>
            )}
          </div>
        )}
      </div>
    </header>
  );
}
