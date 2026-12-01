import { useRef, useEffect, useState, useMemo } from 'react';
import { filterCurrentCycles, isRealise } from '../../lib/cqCycles';
import { Bell } from 'lucide-react';
import { useLocation, useParams, useNavigate } from 'react-router';
import { useQuery, useQueries } from '@tanstack/react-query';
import { api } from '../../lib/api';
import { statusFromDate } from '../../lib/status';
import { formatDateFr } from '../../lib/dates';
import { habilitationDeadlines, latestVerifications, verificationDeadline } from '../../lib/deadlines';
import { competenceDeadlines } from '../../lib/competenceDeadlines';
import { etablissementEcheances } from '../../lib/etablissementEcheances';
import { useTodayIso } from '../../hooks/useMidnightRefresh';
import type { Etablissement, Travailleur, Appareil, VerificationTechnique, ControleQualite, Habilitation } from '../../types/domain';

export default function Topbar() {
  const location = useLocation();
  const params = useParams();
  const navigate = useNavigate();

  const { data: etablissement } = useQuery<Etablissement>({
    queryKey: ['etablissement', 1],
    queryFn: () => api.etablissement.get(1),
    staleTime: 60_000,
  });

  const { data: verifications = [] } = useQuery<VerificationTechnique[]>({
    queryKey: ['verifications'],
    queryFn: () => api.verification.list(),
    staleTime: 60_000,
  });

  const { data: controleQualites = [] } = useQuery<ControleQualite[]>({
    queryKey: ['controles'],
    queryFn: () => api.controleQualite.list(),
    staleTime: 60_000,
  });

  const { data: appareils = [] } = useQuery<Appareil[]>({
    queryKey: ['appareils'],
    queryFn: () => api.appareil.list(),
    staleTime: 60_000,
  });

  const { data: travailleurs = [] } = useQuery<Travailleur[]>({
    queryKey: ['travailleurs'],
    queryFn: () => api.travailleur.list(),
    staleTime: 60_000,
  });

  const habilitationQueries = useQueries({
    queries: travailleurs.map((t) => ({
      queryKey: ['habilitation', 'raw', t.id],
      queryFn: () => api.habilitation.getForTravailleur(t.id),
    })),
  });

  // Compétences expirées : même règle que la page Actions, le tableau de bord et la barre latérale.
  const { data: competenceRefs = [] } = useQuery({
    queryKey: ['competenceRefs'],
    queryFn: () => api.competence.list(),
    staleTime: 60_000,
  });
  const competencesGeneralesQueries = useQueries({
    queries: travailleurs.map((t) => ({
      queryKey: ['competenceGeneral', t.id],
      queryFn: () => api.competence.generalGetForTravailleur(t.id),
    })),
  });
  const competencesAppareilQueries = useQueries({
    queries: travailleurs.map((t) => ({
      queryKey: ['competence', t.id],
      queryFn: () => api.competence.getForTravailleur(t.id),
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
  const [panelOpen, setPanelOpen] = useState(false);
  const bellRef = useRef<HTMLButtonElement>(null);
  const panelRef = useRef<HTMLDivElement>(null);

  const retardActions = useMemo(() => {
    const items: { label: string; detail: string; path: string }[] = [];

    // Deduplicate: keep only the most recent verification per (appareil_id, type_)
    const latestVerifs = latestVerifications(verifications);
    latestVerifs.forEach((v) => {
      const deadline = verificationDeadline(v);
      if (deadline && statusFromDate(deadline) === 'en_retard') {
        items.push({
          label: `Vérification — ${v.type_}`,
          detail: `Échue le ${formatDateFr(deadline)}`,
          path: `/appareils/${v.appareil_id}`,
        });
      }
    });

    filterCurrentCycles(controleQualites).forEach((cq) => {
      if (isRealise(cq)) return;
      if (statusFromDate(cq.date_echeance) === 'en_retard') {
        items.push({
          label: `Contrôle qualité — ${cq.type_}`,
          detail: `Échue le ${formatDateFr(cq.date_echeance)}`,
          path: `/appareils/${cq.appareil_id}`,
        });
      }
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
        { label: `Dosimétrie passive — ${name}`, deadline: dl.dosimetriePassive },
        { label: `Dosimétrie opérationnelle — ${name}`, deadline: dl.dosimetrieOperationnelle },
        { label: `Visite médicale — ${name}`, deadline: dl.visiteMedicale },
      ];
      habItems.forEach(({ label, deadline }) => {
        if (deadline && statusFromDate(deadline) === 'en_retard') {
          items.push({ label, detail: `Échue le ${formatDateFr(deadline)}`, path: `/travailleurs/${t.id}` });
        }
      });
    });

    // Compétences expirées (la bibliothèque est l'unique source du libellé ; nom de l'appareil
    // pour une compétence propre à un appareil, comme la page Actions).
    // Réponse absente ou mal formée tolérée, comme competenceDeadlines.
    const appareilMap = new Map((Array.isArray(appareils) ? appareils : []).map((a) => [a.id, a]));
    travailleurs.forEach((t, idx) => {
      competenceDeadlines(
        competenceRefs,
        competencesGeneralesQueries[idx]?.data ?? [],
        competencesAppareilQueries[idx]?.data ?? [],
        (appareilId) => appareilMap.get(appareilId)?.designation,
      ).forEach((c) => {
        if (statusFromDate(c.deadline, c.alertMonths) === 'en_retard') {
          items.push({
            label: `${c.libelle} — ${t.prenom} ${t.nom}`,
            detail: `Échue le ${formatDateFr(c.deadline)}`,
            path: `/travailleurs/${t.id}`,
          });
        }
      });
    });

    // Établissement : numéro d'enregistrement / inventaire IRSN échus.
    etablissementEcheances(etablissement).forEach((e) => {
      if (e.status === 'en_retard') {
        items.push({ label: `${e.libelle} — établissement`, detail: `Échu le ${formatDateFr(e.deadline)}`, path: '/etablissement' });
      }
    });

    return items;
  }, [verifications, controleQualites, travailleurs, habilitationQueries, competenceRefs, competencesGeneralesQueries, competencesAppareilQueries, appareils, etablissement, jour]); // eslint-disable-line react-hooks/exhaustive-deps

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
    if (pathname === '/competences') return 'Compétences';

    return 'PCR Manager';
  };

  return (
    <header className="sticky top-0 z-10 h-14 bg-surface border-b border-border flex items-center gap-4 px-6">
      {/* Breadcrumb */}
      <div className="flex items-center gap-2 text-[13px] text-textSoft">
        <span>{etablissement?.denomination ?? 'PCR Manager'}</span>
        <span className="opacity-50">›</span>
        <span className="text-text font-semibold">{getPageLabel()}</span>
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
                    onClick={() => { navigate(action.path); setPanelOpen(false); }}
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
