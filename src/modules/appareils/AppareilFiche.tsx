// Fiche appareil (lot H) : onglets « Informations » (dont les travailleurs affectés),
// « Contrôles » (vérifications techniques interne / externe, contrôle qualité en chaîne) et
// « Maintenances » (pannes, préventives) et « Historique » (lot R : toutes les entrées, avec leurs
// actions ; les autres onglets ne montrent que les dernières). Statut : VT interne, VT externe, cycle CQ (CQ externe
// suivant compris) et éléments « À réaliser » ouverts ; pannes et préventives sans effet.
import { useCallback, useMemo, useState } from 'react';
import { useParams, useNavigate, useSearchParams } from 'react-router';
import { useQuery, useMutation, useQueryClient } from '@tanstack/react-query';
import { ChevronLeft, Trash2 } from 'lucide-react';
import { api } from '../../lib/api';
import FicheAutreEtablissement from '../../components/ui/FicheAutreEtablissement';
import { useEtablissementId } from '../../context/EtablissementActifContext';
import { statusToBadgeVariant } from '../../lib/status';
import { Button } from '../../components/ui/Button';
import { Badge } from '../../components/ui/Badge';
import { PageHead } from '../../components/ui/PageHead';
import { FormError } from '../../components/ui/FormField';
import { EditionSectionsProvider, demanderNavigation, useEditionSections } from '../../components/ui/EditionSection';
import { getErrorMessage } from '../../lib/errors';
import { useTodayIso } from '../../hooks/useMidnightRefresh';
import { LIBELLE_STATUT_GLOBAL, appareilEcheances, elementsJamaisFaits, statutAppareil, useDonneesAppareils, type AppareilEcheance } from '../../lib/appareilEcheances';
import { useAlertDelayConfig } from '../../lib/alertDelays';
import AppareilInformations from './AppareilInformations';
import { useEscapeKey } from './labels';
import TravailleursAffectes from '../formations/TravailleursAffectes';
import VerificationTechniqueCard from './VerificationsTechniques';
import ControleQualiteCard from './ControleQualiteCard';
import MaintenancesOnglet from './MaintenancesOnglet';
import HistoriqueControles from '../historique/HistoriqueControles';
import type { HistoriqueControles as DonneesHistorique } from '../../types/domain';

export const ONGLETS = [
  { id: 'informations', label: 'Informations' },
  { id: 'controles', label: 'Contrôles' },
  { id: 'maintenances', label: 'Maintenances' },
  { id: 'historique', label: 'Historique' },
] as const;
export type Onglet = typeof ONGLETS[number]['id'];

function estOnglet(v: string | null): v is Onglet {
  return ONGLETS.some(o => o.id === v);
}

/** Ce qui manque pour que l'appareil soit « à jour » (statut « À compléter »). */
export function donneesManquantes(echeances: AppareilEcheance[]): string[] {
  const nonRenseignee = (kind: AppareilEcheance['kind']) => echeances.some(e => e.kind === kind && e.status === 'non_applicable');
  return [
    nonRenseignee('vt_interne') && 'vérification technique interne',
    nonRenseignee('vt_externe') && 'vérification technique externe',
    (nonRenseignee('cq_externe') || !echeances.some(e => e.kind === 'cq_externe' || e.kind === 'cq_interne')) && 'contrôle qualité externe',
    nonRenseignee('cq_interne') && 'date d’un contrôle qualité interne',
  ].filter(Boolean) as string[];
}

function pluriel(n: number, singulier: string, plurielMot = `${singulier}s`): string {
  return `${n} ${n > 1 ? plurielMot : singulier}`;
}

export default function AppareilFiche() {
  const { id } = useParams<{ id: string }>();
  // Lot O2 : sections éditables en place. Une autre fiche repart d'un état neuf : jamais une
  // section ouverte sur l'appareil précédent.
  return (
    <EditionSectionsProvider key={id}>
      <FicheAppareil />
    </EditionSectionsProvider>
  );
}

function FicheAppareil() {
  const { id } = useParams<{ id: string }>();
  const appareilId = Number(id);
  const navigate = useNavigate();
  const etablissementIdActif = useEtablissementId();
  const queryClient = useQueryClient();
  const { active, terminer, occupe } = useEditionSections();
  const [searchParams, setSearchParams] = useSearchParams();
  const ongletParam = searchParams.get('onglet');
  const onglet: Onglet = estOnglet(ongletParam) ? ongletParam : 'informations';
  /** false : section modifiée, confirmation affichée dans la section (l'onglet ne change pas). */
  // Pendant un enregistrement, l'onglet ne change pas (section démontée en cours d'envoi sinon).
  const choisirOnglet = (o: Onglet): boolean => {
    if (o === onglet) return true;
    if (occupe) return false;
    const libelle = ONGLETS.find(x => x.id === o)!.label;
    const href = `/appareils/${id}${o === 'informations' ? '' : `?onglet=${o}`}`;
    if (!demanderNavigation(href, { libelle: `Abandonner et ouvrir l'onglet « ${libelle} »`, replace: true, focus: `onglet-${o}` })) return false;
    if (active !== null) terminer(active);
    setSearchParams(o === 'informations' ? {} : { onglet: o }, { replace: true });
    return true;
  };
  const retourListe = () => {
    if (occupe) return;
    if (demanderNavigation('/appareils')) navigate('/appareils');
  };

  const [showDeleteModal, setShowDeleteModal] = useState(false);
  const jour = useTodayIso();

  const appareilKey = ['appareil', id] as const;
  const { data: appareil, dataUpdatedAt } = useQuery({
    queryKey: appareilKey,
    queryFn: () => api.appareil.get(appareilId),
    enabled: !!id,
  });
  const donnees = useDonneesAppareils();
  const config = useAlertDelayConfig();
  const echeances = useMemo(
    () => (appareil ? appareilEcheances(appareil, donnees, config) : []),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [appareil, donnees.verifications, donnees.controles, donnees.grilles, donnees.documents, donnees.pannes, donnees.preventives, config, jour],
  );

  // Onglet « Historique » : les données déjà chargées (et rafraîchies par chaque saisie),
  // recalculées seulement quand elles changent (l'onglet regroupe des années d'entrées).
  const historiqueAppareil = useMemo<DonneesHistorique | null>(() => {
    if (!appareil) return null;
    const verifs = donnees.verifications.filter(v => v.appareil_id === appareil.id);
    const verificationIds = new Set(verifs.map(v => v.id));
    return {
      appareils: [appareil],
      controles: donnees.controles.filter(c => c.appareil_id === appareil.id),
      verifications: verifs,
      grilles: donnees.grilles.filter(g => verificationIds.has(g.verification_id)),
      pannes: donnees.pannes.filter(p => p.appareil_id === appareil.id),
      preventives: donnees.preventives.filter(p => p.appareil_id === appareil.id),
      documents: donnees.documents,
    };
  }, [appareil, donnees.verifications, donnees.controles, donnees.grilles, donnees.pannes, donnees.preventives, donnees.documents]);

  // Formations supprimées avec l'appareil (lot G) : nombre annoncé dans la confirmation.
  const { data: nombreFormations, isError: nombreFormationsInconnu, isFetching: nombreFormationsEnCours } = useQuery({
    queryKey: ['formations', 'count', appareilId],
    queryFn: () => api.formation.countForAppareil(appareilId),
    enabled: !!id && showDeleteModal,
    // Nombre relu à chaque ouverture (jamais un chiffre périmé) et sans nouvelles tentatives : une
    // erreur débloque tout de suite la confirmation.
    retry: false,
    staleTime: 0,
    gcTime: 0,
  });

  const deleteAppareilMutation = useMutation({
    mutationFn: () => api.appareil.delete(appareilId),
    onSuccess: () => {
      // La suppression retire aussi en base les affectations, formations, vérifications (et grilles),
      // contrôles qualité, pannes, préventives et leurs rapports PDF (lignes et fichiers).
      for (const key of ['appareils', 'verifications', 'controles', 'vtGrilles', 'pannes', 'preventives', 'documents', 'travailleurAppareils', 'formations', 'habilitation', 'habilitationRaw']) {
        queryClient.invalidateQueries({ queryKey: [key] });
      }
      navigate('/appareils');
    },
  });

  const closeDelete = useCallback(() => setShowDeleteModal(false), []);
  useEscapeKey(closeDelete, showDeleteModal);

  if (!appareil) return null;
  if (appareil.etablissement_id !== etablissementIdActif) {
    return <FicheAutreEtablissement etablissementId={appareil.etablissement_id} retour="/appareils" libelleRetour="Retour aux appareils" />;
  }

  const verifications = donnees.verifications.filter(v => v.appareil_id === appareil.id);
  const controles = donnees.controles.filter(c => c.appareil_id === appareil.id);
  const pannes = donnees.pannes.filter(p => p.appareil_id === appareil.id);
  const preventives = donnees.preventives.filter(p => p.appareil_id === appareil.id);
  const entites = new Set([
    ...verifications.map(v => `verification:${v.id}`),
    ...controles.map(c => `controle_qualite:${c.id}`),
    ...pannes.map(p => `panne:${p.id}`),
    ...preventives.map(p => `preventive:${p.id}`),
  ]);
  const nombreRapports = donnees.documents.filter(d => entites.has(`${d.entity_type}:${d.entity_id}`)).length;
  const contenuSupprime = [
    verifications.length > 0 && pluriel(verifications.length, 'vérification technique', 'vérifications techniques'),
    controles.length > 0 && pluriel(controles.length, 'contrôle qualité', 'contrôles qualité'),
    pannes.length > 0 && pluriel(pannes.length, 'panne'),
    preventives.length > 0 && pluriel(preventives.length, 'maintenance préventive', 'maintenances préventives'),
    nombreRapports > 0 && pluriel(nombreRapports, 'rapport PDF', 'rapports PDF'),
  ].filter(Boolean) as string[];

  const statut = statutAppareil(echeances);
  const manquants = donneesManquantes(echeances);
  const nombreAr = echeances.filter(e => e.kind === 'ar').length;

  return (
    <div className="espace-y-4">
      <button type="button" onClick={retourListe} className="inline-flex items-center gap-1.5 text-textSoft text-[13px] hover:text-text">
        <ChevronLeft size={14} /> Appareils
      </button>

      <PageHead
        title={appareil.designation}
        sub={<span className="font-mono text-[13px]">{[appareil.marque, appareil.modele, appareil.numero_serie].filter(Boolean).join(' · ') || 'Marque, modèle et n° de série non renseignés'}</span>}
        actions={
          <>
            <Badge
              variant={statut === 'incomplet' ? 'neutral' : statut === 'a_venir' ? 'accent' : statusToBadgeVariant[statut]}
              icon={statut === 'a_venir' ? null : undefined}
              title={statut === 'incomplet' ? `Jamais saisi : ${manquants.join(', ')}` : statut === 'a_venir' ? `Jamais réalisé : ${elementsJamaisFaits(echeances).join(', ')}` : undefined}
              data-testid="statut-appareil"
            >
              {LIBELLE_STATUT_GLOBAL[statut]}
            </Badge>
            <Button variant="dangerGhost" className="inline-flex items-center gap-1.5" onClick={() => setShowDeleteModal(true)}>
              <Trash2 size={14} /> Supprimer
            </Button>
          </>
        }
      />

      <div role="tablist" aria-label="Sections de la fiche appareil" className="flex gap-1 border-b border-border">
        {ONGLETS.map(o => (
          <button
            key={o.id}
            id={`onglet-${o.id}`}
            role="tab"
            type="button"
            aria-selected={onglet === o.id}
            aria-controls={`panneau-${o.id}`}
            tabIndex={onglet === o.id ? 0 : -1}
            onClick={() => choisirOnglet(o.id)}
            onKeyDown={e => {
              if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
              const i = ONGLETS.findIndex(x => x.id === onglet);
              const suivant = ONGLETS[(i + (e.key === 'ArrowRight' ? 1 : ONGLETS.length - 1)) % ONGLETS.length].id;
              if (choisirOnglet(suivant)) setTimeout(() => document.getElementById(`onglet-${suivant}`)?.focus(), 0);
            }}
            className={[
              'px-3.5 py-2 text-[13.5px] font-medium -mb-px border-b-2 transition-colors',
              onglet === o.id ? 'border-accent text-accent' : 'border-transparent text-textSoft hover:text-text',
            ].join(' ')}
          >
            {o.label}
            {o.id === 'controles' && nombreAr > 0 && (
              <span className="ml-1.5 inline-flex items-center justify-center rounded-full bg-warnBg text-warn text-[11px] font-semibold px-1.5" title={`${nombreAr} élément(s) à réaliser`}>
                <span aria-hidden="true">{nombreAr}</span>
                <span className="sr-only">{nombreAr > 1 ? `, ${nombreAr} éléments à réaliser` : ', 1 élément à réaliser'}</span>
              </span>
            )}
          </button>
        ))}
      </div>

      <div role="tabpanel" id={`panneau-${onglet}`} aria-labelledby={`onglet-${onglet}`} tabIndex={0}>
        {onglet === 'informations' && (
          <div className="espace-y-4">
            <AppareilInformations appareil={appareil} dataUpdatedAt={dataUpdatedAt} cle={appareilKey} />
            <TravailleursAffectes appareilId={appareil.id} designation={appareil.designation} />
          </div>
        )}

        {onglet === 'controles' && (
          <div className="grid grid-cols-2 gap-3.5">
            <VerificationTechniqueCard appareil={appareil} type="annuelle_interne" echeances={echeances} verifications={verifications} grilles={donnees.grilles} documents={donnees.documents} />
            <VerificationTechniqueCard appareil={appareil} type="triennale_externe" echeances={echeances} verifications={verifications} grilles={donnees.grilles} documents={donnees.documents} />
            <ControleQualiteCard appareil={appareil} echeances={echeances} controles={controles} documents={donnees.documents} />
          </div>
        )}

        {onglet === 'maintenances' && (
          <MaintenancesOnglet appareilId={appareil.id} pannes={pannes} preventives={preventives} documents={donnees.documents} />
        )}

        {onglet === 'historique' && historiqueAppareil && (
          <HistoriqueControles donnees={historiqueAppareil} />
        )}
      </div>

      {showDeleteModal && (
        <div style={{ marginTop: 0 }} className="fixed inset-0 bg-black/50 flex items-center justify-center z-50" onClick={() => setShowDeleteModal(false)}>
          <div role="dialog" aria-modal="true" aria-label="Supprimer l'appareil" className="bg-surface border border-border rounded-lg shadow-lg w-full max-w-sm p-6" onClick={e => e.stopPropagation()}>
            <h2 className="text-lg font-semibold mb-2">Supprimer l'appareil</h2>
            <p className="text-sm text-textMuted mb-3">
              Êtes-vous sûr de vouloir supprimer <strong>{appareil.designation}</strong> ? Cette action est irréversible.
            </p>
            <p className="text-sm text-textMuted mb-3" data-testid="suppression-contenu">
              {contenuSupprime.length > 0
                ? `Seront aussi supprimés : ${contenuSupprime.join(', ')}, ainsi que les affectations des travailleurs.`
                : 'Les affectations des travailleurs à cet appareil seront aussi supprimées.'}
            </p>
            <p className="text-sm text-textMuted mb-6" data-testid="suppression-formations">
              {nombreFormationsInconnu && !nombreFormationsEnCours
                ? 'Les formations des travailleurs à cet appareil seront aussi supprimées.'
                : nombreFormationsEnCours || nombreFormations === undefined
                ? 'Calcul des formations concernées…'
                : nombreFormations === 0
                ? "Aucune formation de travailleur à cet appareil n'est enregistrée."
                : `${nombreFormations} formation${nombreFormations > 1 ? 's' : ''} de travailleur${nombreFormations > 1 ? 's' : ''} à cet appareil ${nombreFormations > 1 ? 'seront aussi supprimées' : 'sera aussi supprimée'}.`}
            </p>
            {deleteAppareilMutation.isError && (
              <FormError className="mb-4">
                {getErrorMessage(deleteAppareilMutation.error, "Impossible de supprimer l'appareil")}
              </FormError>
            )}
            <div className="flex gap-3 justify-end">
              <Button variant="ghost" onClick={() => setShowDeleteModal(false)}>Annuler</Button>
              <Button
                variant="primary"
                className="bg-danger hover:bg-danger/90"
                onClick={() => deleteAppareilMutation.mutate()}
                // Attend le nombre de formations supprimées (ou son échec) : la confirmation l'annonce.
                disabled={deleteAppareilMutation.isPending || (nombreFormationsEnCours || (nombreFormations === undefined && !nombreFormationsInconnu))}
              >
                {deleteAppareilMutation.isPending ? 'Suppression...' : 'Supprimer'}
              </Button>
            </div>
          </div>
        </div>
      )}
    </div>
  );
}
