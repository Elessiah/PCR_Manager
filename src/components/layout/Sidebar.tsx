import { LayoutDashboard, Building2, Users, Wrench, ListChecks, BookOpen, LogOut } from 'lucide-react';
import { filterCurrentCycles, isRealise } from '../../lib/cqCycles';
import { NavLink, useLocation, useNavigate } from 'react-router';
import { useQuery, useQueries } from '@tanstack/react-query';
import { useAuth } from '../../context/AuthContext';
import { api } from '../../lib/api';
import { statusFromDate } from '../../lib/status';
import { competenceDeadlines } from '../../lib/competenceDeadlines';
import { competenceActions } from '../../lib/evaluationActions';
import { formatSiret } from '../../lib/formats';
import { latestVerifications, verificationDeadline } from '../../lib/deadlines';
import { ALERT_MONTHS } from '../../lib/appareilStatus';
import { HAB_ITEM_TYPES, habilitationItemStatuses, useAlertDelayConfig } from '../../lib/alertDelays';
import type { StatusColor } from '../../lib/status';
import { etablissementEcheances } from '../../lib/etablissementEcheances';
import { useTodayIso } from '../../hooks/useMidnightRefresh';
import type { Etablissement, Travailleur, Appareil, VerificationTechnique, ControleQualite, Habilitation, HabilitationStatus } from '../../types/domain';

interface NavItem {
  to: string;
  icon: React.ReactNode;
  label: string;
  count?: number;
  countVariant?: 'accent' | 'danger' | 'warn' | 'neutral';
}

function getInitials(denomination: string | null | undefined): string {
  if (!denomination) return '?';
  return denomination
    .split(' ')
    .map(word => word[0])
    .join('')
    .toUpperCase()
    .slice(0, 3);
}

/** L'entrée « Évaluations » reste active sur les pages de rédaction / modification. */
function estEvaluation(to: string, pathname: string): boolean {
  return to === '/competences' && pathname.startsWith('/evaluations/');
}

export default function Sidebar() {
  const { logout } = useAuth();
  const navigate = useNavigate();
  const { pathname } = useLocation();

  const handleLogout = () => {
    logout();
    navigate('/login', { replace: true });
  };

  const { data: etablissement } = useQuery<Etablissement>({
    queryKey: ['etablissement', 1],
    queryFn: () => api.etablissement.get(1),
    staleTime: 60_000,
  });

  const { data: travailleurs = [] } = useQuery<Travailleur[]>({
    queryKey: ['travailleurs'],
    queryFn: () => api.travailleur.list(),
    staleTime: 60_000,
  });

  const { data: appareils = [] } = useQuery<Appareil[]>({
    queryKey: ['appareils'],
    queryFn: () => api.appareil.list(),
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

  const habilitationQueries = useQueries({
    queries: travailleurs.map((t) => ({
      queryKey: ['habilitation', 'raw', t.id],
      queryFn: () => api.habilitation.getForTravailleur(t.id),
    })),
  });

  const habStatusQueries = useQueries({
    queries: travailleurs.map((t) => ({
      queryKey: ['habilitation', t.id],
      queryFn: () => api.habilitation.compute(t.id),
    })),
  });

  const { data: competenceRefs = [] } = useQuery({
    queryKey: ['competenceRefs'],
    queryFn: () => api.competence.list(),
    staleTime: 60_000,
  });
  const { data: dernieresEvaluations = [] } = useQuery({
    queryKey: ['evaluations', 'dernieres'],
    queryFn: () => api.evaluation.dernieres(),
  });
  const competencesAppareilQueries = useQueries({
    queries: travailleurs.map((t) => ({
      queryKey: ['competence', t.id],
      queryFn: () => api.competence.getForTravailleur(t.id),
    })),
  });

  const alertConfig = useAlertDelayConfig();
  // Re-rendu à minuit : le compteur dépend de la date du jour (statusFromDate).
  useTodayIso();

  const computeActionsCounter = (): { count: number; variant: 'danger' | 'warn' | 'neutral' } => {
    let retard = 0;
    let aPrevoir = 0;
    let nonRenseigne = 0;

    const tallyStatus = (s: StatusColor) => {
      if (s === 'en_retard') retard++;
      else if (s === 'a_prevoir') aPrevoir++;
      else if (s === 'non_applicable') nonRenseigne++;
    };
    // Appareils : seuil fixe de 3 mois (comme la page Actions).
    const track = (deadline: string | null) => tallyStatus(statusFromDate(deadline, ALERT_MONTHS));

    // Vérifications techniques : seulement la plus récente par (appareil, type)
    const latestVerifs = latestVerifications(verifications);
    latestVerifs.forEach((v) => {
      const deadline = verificationDeadline(v);
      if (deadline) track(deadline);
    });

    // Appareils sans vérification → non renseigné
    appareils.forEach((appareil) => {
      if (!latestVerifs.has(`${appareil.id}:annuelle_interne`)) nonRenseigne++;
      if (!latestVerifs.has(`${appareil.id}:triennale_externe`)) nonRenseigne++;
    });

    // Contrôles qualité non réalisés
    filterCurrentCycles(controleQualites).forEach((cq) => {
      if (isRealise(cq)) return;
      track(cq.date_echeance);
    });

    // Habilitations
    const habMap = new Map<number, Habilitation>();
    habilitationQueries.forEach((q, idx) => {
      if (q.data && travailleurs[idx]) habMap.set(travailleurs[idx].id, q.data);
    });

    const habStatusMap = new Map<number, HabilitationStatus>();
    habStatusQueries.forEach((q, idx) => {
      if (q.data && travailleurs[idx]) habStatusMap.set(travailleurs[idx].id, q.data as HabilitationStatus);
    });

    // Compétences à renouveler / expirées : même règle que la page Actions (une par compétence).
    travailleurs.forEach((_t, idx) => {
      competenceDeadlines(
        competenceRefs,
        competencesAppareilQueries[idx]?.data ?? [],
        () => undefined,
      ).forEach((c) => tallyStatus(statusFromDate(c.deadline, c.alertMonths)));
    });

    travailleurs.forEach((t) => {
      // Compétences des appareils et évaluation des compétences (lot F) : sans échéance,
      // comptées d'après le statut calculé (même sans ligne d'habilitation lue).
      nonRenseigne += competenceActions(
        habStatusMap.get(t.id)?.details,
        dernieresEvaluations.find((e) => e.travailleur_id === t.id),
      ).length;

      const hab = habMap.get(t.id);
      if (!hab) return;

      // Délai d'alerte par item (travailleur > établissement > défaut), comme la page Actions.
      // Échéance absente → « non renseigné ».
      const it = habilitationItemStatuses(hab, alertConfig);
      HAB_ITEM_TYPES.forEach(k => tallyStatus(it[k].status));
    });

    // Établissement : numéro d'enregistrement (rappel 6 mois) et inventaire IRSN (1 mois).
    etablissementEcheances(etablissement).forEach(e => tallyStatus(e.status));

    const count = retard + aPrevoir + nonRenseigne;
    const variant = retard > 0 ? 'danger' : aPrevoir > 0 ? 'warn' : 'neutral';
    return { count, variant };
  };

  const actionsCounter = computeActionsCounter();

  const navItems: NavItem[] = [
    { to: '/', icon: <LayoutDashboard size={16} strokeWidth={1.75} />, label: 'Dashboard' },
    { to: '/etablissement', icon: <Building2 size={16} strokeWidth={1.75} />, label: 'Établissement' },
    { to: '/travailleurs', icon: <Users size={16} strokeWidth={1.75} />, label: 'Travailleurs', count: travailleurs.length, countVariant: 'accent' },
    { to: '/appareils', icon: <Wrench size={16} strokeWidth={1.75} />, label: 'Appareils', count: appareils.length, countVariant: 'accent' },
    { to: '/competences', icon: <BookOpen size={16} strokeWidth={1.75} />, label: 'Évaluations' },
    { to: '/actions', icon: <ListChecks size={16} strokeWidth={1.75} />, label: 'Actions', count: actionsCounter.count, countVariant: actionsCounter.variant },
  ];

  return (
    <aside className="sticky top-0 h-screen w-60 bg-surface border-r border-border flex flex-col">
      {/* Brand */}
      <div className="flex items-center gap-2.5 px-4 pt-4 pb-3.5 border-b border-border">
        <img
          src="/logo.png"
          alt="PCR Manager"
          className="w-8 h-8 flex-shrink-0 rounded"
        />
        <div>
          <div className="font-bold text-sm tracking-tight">Gestionnaire PCR</div>
          <div className="text-[11px] text-textSoft mt-px">Suivi radioprotection</div>
        </div>
      </div>

      {/* Navigation */}
      <nav className="flex flex-col gap-px flex-1 px-2.5 pt-3">
        <div className="text-[11px] font-semibold text-textSoft uppercase tracking-[0.06em] px-2.5 pt-3.5 pb-1.5">
          Navigation
        </div>

        {navItems.map((item) => (
          <NavLink
            key={item.to}
            to={item.to}
            className={({ isActive }) => `flex items-center gap-2.5 px-2.5 py-[7px] rounded text-[13.5px] font-medium ${
              isActive || estEvaluation(item.to, pathname)
                ? 'bg-accentSoft text-accent'
                : 'text-textMuted hover:bg-surfaceHover hover:text-text'
            }`}
            end={item.to === '/'}
          >
            {({ isActive: actifRoute }) => {
              const isActive = actifRoute || estEvaluation(item.to, pathname);
              return (
              <>
                <span className="flex-shrink-0">{item.icon}</span>
                <span className="flex-1">{item.label}</span>
                {item.count !== undefined && (
                  <span
                    className={`text-[11px] font-semibold px-[6px] py-px rounded-full border tabular-nums ${
                      item.countVariant === 'danger'
                        ? 'bg-dangerBg border-dangerBorder text-danger'
                        : item.countVariant === 'warn'
                        ? 'bg-warnBg border-warnBorder text-warn'
                        : item.countVariant === 'neutral'
                        ? 'bg-neutralBg border-neutralBorder text-textMuted'
                        : isActive
                        ? 'bg-white border-accentSoftBorder text-accent'
                        : 'bg-neutralBg border-neutralBorder text-textMuted'
                    }`}
                  >
                    {item.count}
                  </span>
                )}
              </>
              );
            }}
          </NavLink>
        ))}

        {/* Établissement Section */}
        <div className="pt-3.5 mt-1.5">
          <div className="text-[11px] font-semibold text-textSoft uppercase tracking-[0.06em] px-2.5 pt-3.5 pb-1.5">
            Établissement
          </div>
          <div className="bg-surface2 border border-border rounded px-3 py-2.5 mx-1.5 my-1">
            <div className="text-[12.5px] font-semibold leading-tight">
              {etablissement?.denomination ?? '—'}
            </div>
            <div className="text-[11px] text-textSoft mt-1">
              {etablissement?.ville ?? '—'}
            </div>
            <div className="text-[10.5px] font-mono text-textSoft mt-1">
              {etablissement?.siret ? `SIRET ${formatSiret(etablissement.siret)}` : '—'}
            </div>
          </div>
        </div>
      </nav>

      {/* Footer */}
      <div className="flex items-center gap-2.5 px-3 py-3 border-t border-border">
        <div
          className="w-[30px] h-[30px] rounded-full grid place-items-center font-bold text-xs text-accent flex-shrink-0"
          style={{ background: 'oklch(0.85 0.04 245)' }}
        >
          {etablissement ? getInitials(etablissement.denomination) : '—'}
        </div>
        <div>
          <div className="text-[13px] font-semibold leading-tight">
            {etablissement?.denomination ?? '—'}
          </div>
          <div className="text-[11px] text-textSoft">
            PCR · Administrateur
          </div>
        </div>
        <button
          onClick={handleLogout}
          title="Se déconnecter"
          className="ml-auto w-7 h-7 rounded grid place-items-center text-textSoft hover:bg-surface2 hover:text-danger transition-colors"
        >
          <LogOut size={14} />
        </button>
      </div>
    </aside>
  );
}
