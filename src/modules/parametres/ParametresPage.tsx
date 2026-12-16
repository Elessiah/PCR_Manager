import { useCallback, useEffect, useRef, useState } from 'react';
import { useNavigate } from 'react-router';
import { useQuery, useQueryClient } from '@tanstack/react-query';
import { toast } from 'sonner';
import { api, type EtatSauvegarde, type MethodesConnexion } from '../../lib/api';
import { isoToFr } from '../../lib/dates';
import { helloErrorMessage, sanitizeTotp, totpErrorMessage } from '../auth/authErrors';

/** Action sur les méthodes de connexion, exécutée après confirmation par une méthode active. */
type Action = 'ajouter-hello' | 'retirer-hello' | 'ajouter-totp' | 'reconfigurer-totp' | 'retirer-totp';

const LIBELLES_ACTION: Record<Action, string> = {
  'ajouter-hello': 'activer Windows Hello',
  'retirer-hello': 'retirer Windows Hello',
  'ajouter-totp': 'ajouter le code TOTP',
  'reconfigurer-totp': 'reconfigurer le code TOTP',
  'retirer-totp': 'retirer le code TOTP',
};

/** Texte « Dernière sauvegarde : … » (dates affichées JJ/MM/AAAA). */
export function texteDerniereSauvegarde(etat: EtatSauvegarde): string {
  if (!etat.derniere_sauvegarde || etat.jours === null) return 'Dernière sauvegarde : aucune';
  const date = isoToFr(etat.derniere_sauvegarde);
  if (etat.jours < 0) return `Dernière sauvegarde : le ${date} (postérieure à la date de ce poste : vérifiez l'horloge)`;
  if (etat.jours === 0) return `Dernière sauvegarde : aujourd'hui (${date})`;
  if (etat.jours === 1) return `Dernière sauvegarde : il y a 1 jour (${date})`;
  return `Dernière sauvegarde : il y a ${etat.jours} jours (${date})`;
}

/** Texte « N modification(s) depuis la dernière sauvegarde » (compteur du rappel des 50 écritures). */
export function texteModifications(n: number): string {
  if (n <= 0) return 'Aucune modification depuis la dernière sauvegarde.';
  return n === 1 ? '1 modification depuis la dernière sauvegarde.' : `${n} modifications depuis la dernière sauvegarde.`;
}

/** Fenêtre de confirmation par une méthode active (Windows Hello ou code TOTP). */
function Confirmation({ methodes, action, onConfirme, onAnnuler }: {
  methodes: MethodesConnexion;
  action: Action;
  onConfirme: () => Promise<void>;
  onAnnuler: () => void;
}) {
  const [code, setCode] = useState('');
  const [enCours, setEnCours] = useState(false);
  const [erreur, setErreur] = useState<string | null>(null);
  const dialogRef = useRef<HTMLDivElement>(null);
  const helloRef = useRef<HTMLButtonElement>(null);
  const inputRef = useRef<HTMLInputElement>(null);
  const derniereRef = useRef<'hello' | 'totp' | null>(null);
  const onAnnulerRef = useRef(onAnnuler);
  onAnnulerRef.current = onAnnuler;

  // Focus initial dans la fenêtre, puis retour au bouton déclencheur à la fermeture.
  useEffect(() => {
    const precedent = document.activeElement as HTMLElement | null;
    return () => { if (precedent?.isConnected) precedent.focus(); };
  }, []);

  // Focus : Windows Hello si actif, sinon le champ ; après un échec, la méthode qui vient d'être
  // utilisée (le champ est désactivé pendant la vérification et perd le focus).
  useEffect(() => {
    if (enCours) return;
    const cible = derniereRef.current === 'totp' && methodes.totp
      ? inputRef.current
      : (methodes.hello ? helloRef.current : inputRef.current);
    cible?.focus();
  }, [enCours, methodes.hello, methodes.totp]);

  const surClavier = (e: React.KeyboardEvent<HTMLDivElement>) => {
    if (e.key === 'Escape') {
      if (!enCours) { e.stopPropagation(); onAnnulerRef.current(); }
      return;
    }
    if (e.key !== 'Tab' || !dialogRef.current) return;
    const focusables = Array.from(
      dialogRef.current.querySelectorAll<HTMLElement>('button:not([disabled]), input:not([disabled])'),
    );
    if (focusables.length === 0) { e.preventDefault(); return; }
    const premier = focusables[0];
    const dernier = focusables[focusables.length - 1];
    const actif = document.activeElement;
    if (e.shiftKey && (actif === premier || !dialogRef.current.contains(actif))) {
      e.preventDefault(); dernier.focus();
    } else if (!e.shiftKey && (actif === dernier || !dialogRef.current.contains(actif))) {
      e.preventDefault(); premier.focus();
    }
  };

  const confirmer = useCallback(async (methode: 'hello' | 'totp', valeur?: string) => {
    if (enCours) return;
    setEnCours(true);
    setErreur(null);
    derniereRef.current = methode;
    try {
      await api.connexion.confirmer(methode, valeur);
      await onConfirme();
    } catch (e) {
      setErreur(methode === 'hello' ? helloErrorMessage(e) : totpErrorMessage(e, 'login'));
      setCode('');
    } finally {
      setEnCours(false);
    }
  }, [enCours, onConfirme]);

  return (
    <div
      ref={dialogRef}
      onKeyDown={surClavier}
      role="dialog"
      aria-modal="true"
      aria-labelledby="confirmation-titre"
      className="fixed top-0 right-0 bottom-0 left-0 z-50 bg-black/40 flex items-center justify-center p-4"
    >
      <div className="bg-surface border border-border rounded-xl shadow-xl w-full max-w-sm p-6 espace-y-4">
        <h2 id="confirmation-titre" className="text-lg font-semibold">Confirmez votre identité</h2>
        <p className="text-sm text-textSoft">
          Pour {LIBELLES_ACTION[action]}, confirmez avec une méthode de connexion active.
        </p>
        {erreur && <p role="alert" className="text-danger text-sm">{erreur}</p>}
        {methodes.hello && (
          <button
            ref={helloRef}
            type="button"
            disabled={enCours}
            onClick={() => confirmer('hello')}
            className="w-full py-2.5 rounded-lg bg-accent text-white font-semibold text-sm hover:bg-accent/90 disabled:opacity-60"
          >
            Confirmer avec Windows Hello
          </button>
        )}
        {methodes.totp && (
          <input
            ref={inputRef}
            type="text"
            inputMode="numeric"
            autoComplete="one-time-code"
            aria-label="Code TOTP à 6 chiffres"
            placeholder="123456"
            value={code}
            disabled={enCours}
            onChange={e => {
              const chiffres = sanitizeTotp(e.target.value);
              setCode(chiffres);
              if (chiffres.length === 6) confirmer('totp', chiffres);
            }}
            className="w-full text-center text-2xl tracking-[0.4em] font-mono py-2 px-3 rounded-lg bg-surface2 border border-border"
          />
        )}
        <button
          type="button"
          onClick={onAnnuler}
          disabled={enCours}
          className="w-full py-2 text-sm text-textSoft hover:text-text"
        >
          Annuler
        </button>
      </div>
    </div>
  );
}

/**
 * Section « Écran » (lot W5) : fenêtre exclue des captures et du partage d'écran, activé par
 * défaut. Le réglage n'est affiché qu'une fois lu (jamais un état supposé).
 */
function CapturesEcran() {
  const qc = useQueryClient();
  const [enCours, setEnCours] = useState(false);
  const [erreur, setErreur] = useState<string | null>(null);
  const { data: exclure, error: erreurLecture, isFetching, refetch } = useQuery({
    queryKey: ['captures-ecran'],
    queryFn: () => api.parametres.capturesEcranEtat(),
    staleTime: 0,
  });

  // Une lecture réussie rend l'état réel : l'erreur d'une écriture précédente n'a plus lieu d'être.
  useEffect(() => {
    if (exclure !== undefined && !erreurLecture) setErreur(null);
  }, [exclure, erreurLecture]);

  // La case reste active pendant l'écriture (un `disabled` ferait perdre le focus clavier) :
  // un second changement est simplement ignoré.
  const changer = async (valeur: boolean) => {
    if (enCours) return;
    setEnCours(true);
    setErreur(null);
    try {
      const applique = await api.parametres.capturesEcranDefinir(valeur);
      qc.setQueryData(['captures-ecran'], applique);
      // Le retour « autorisé » est annoncé par l'avertissement persistant ci-dessous.
      if (applique) toast.success("PCR Manager est masqué dans les captures et le partage d'écran.");
    } catch (e) {
      setErreur(typeof e === 'string' && e ? e : "Le réglage des captures d'écran n'a pas pu être enregistré : il reste tel qu'il était.");
      await qc.invalidateQueries({ queryKey: ['captures-ecran'] });
    } finally {
      setEnCours(false);
    }
  };

  return (
    <section aria-labelledby="parametres-ecran" aria-busy={exclure === undefined && !erreurLecture} className="bg-surface border border-border rounded-lg p-5 espace-y-3">
      <h2 id="parametres-ecran" className="text-base font-semibold">Écran</h2>
      {exclure === undefined && !erreurLecture && (
        <p className="text-sm text-textSoft">Chargement du réglage…</p>
      )}
      {erreurLecture && exclure === undefined && (
        <div className="flex items-center gap-3">
          <p role="alert" className="text-danger text-sm">Impossible de lire le réglage des captures d'écran.</p>
          <button
            type="button"
            onClick={() => { void refetch(); }}
            disabled={isFetching}
            className="px-3 py-1.5 text-sm border border-border rounded-md hover:bg-surface2 disabled:opacity-50"
          >
            Réessayer
          </button>
        </div>
      )}
      {exclure !== undefined && (
        <>
          <label className="flex items-start gap-3 text-sm cursor-pointer">
            <input
              type="checkbox"
              checked={exclure}
              aria-busy={enCours}
              onChange={e => { void changer(e.target.checked); }}
              aria-describedby="captures-ecran-aide"
              className="mt-0.5 w-4 h-4 accent-accent cursor-pointer focus-visible:outline-solid focus-visible:outline-2 focus-visible:outline-offset-2 focus-visible:outline-accent"
            />
            <span className="font-medium">Masquer PCR Manager dans les captures et le partage d'écran (recommandé)</span>
          </label>
          <p id="captures-ecran-aide" className="text-xs text-textSoft">
            Les captures d'écran, l'Outil Capture, les enregistrements et le partage d'écran (Teams, assistance à
            distance…) n'affichent pas le contenu de cette fenêtre. Désactivez seulement le temps d'une capture
            nécessaire, puis réactivez.
          </p>
          <div aria-live="polite">
            {!exclure && (
              <p className="text-sm text-warn bg-warnBg border border-warnBorder rounded-md px-3 py-2">
                Les captures et le partage d'écran montrent les données affichées par PCR Manager.
              </p>
            )}
          </div>
        </>
      )}
      {erreur && <p role="alert" className="text-danger text-sm">{erreur}</p>}
    </section>
  );
}

/** Page « Paramètres » (lot W2) : méthodes de connexion, rappel de sauvegarde, écran (lot W5). */
export default function ParametresPage() {
  const navigate = useNavigate();
  const qc = useQueryClient();
  const [action, setAction] = useState<Action | null>(null);

  const { data: methodes, error: erreurMethodes } = useQuery({
    queryKey: ['methodes-connexion'],
    queryFn: () => api.connexion.methodes(),
    staleTime: 0,
  });
  const { data: sauvegarde } = useQuery({
    queryKey: ['sauvegarde-etat'],
    queryFn: () => api.parametres.sauvegardeEtat(),
    staleTime: 0,
  });

  const executer = useCallback(async () => {
    if (!action) return;
    switch (action) {
      case 'ajouter-hello': {
        const nonAtteste = await api.connexion.helloActiver();
        toast.success('Windows Hello est activé.');
        if (nonAtteste) {
          toast.warning("L'attestation de la clé Windows Hello n'a pas pu être vérifiée ; la clé de la base reste aussi protégée par le TPM.");
        }
        break;
      }
      case 'retirer-hello':
        await api.connexion.helloRetirer();
        toast.success('Windows Hello est retiré.');
        break;
      case 'retirer-totp':
        await api.totpAuth.revoke();
        toast.success('Le code TOTP est retiré.');
        break;
      case 'ajouter-totp':
      case 'reconfigurer-totp':
        setAction(null);
        navigate('/totp-setup', { state: { retour: '/parametres' } });
        return;
    }
    setAction(null);
    await qc.invalidateQueries({ queryKey: ['methodes-connexion'] });
  }, [action, navigate, qc]);

  const nbActives = methodes ? Number(methodes.hello) + Number(methodes.totp) : 0;
  const derniere = nbActives <= 1;

  return (
    <div className="espace-y-6 max-w-3xl">
      <h1 className="text-2xl font-bold tracking-tight">Paramètres</h1>

      <section aria-labelledby="parametres-connexion" className="bg-surface border border-border rounded-lg p-5 espace-y-4">
        <h2 id="parametres-connexion" className="text-base font-semibold">Connexion</h2>
        {erreurMethodes && (
          <p role="alert" className="text-danger text-sm">Impossible de lire les méthodes de connexion.</p>
        )}
        {methodes && (
          <>
            <p className="text-sm text-textSoft">
              Chaque méthode active suffit pour ouvrir PCR Manager ; il en reste toujours au moins une.
              Avec les deux, la protection est celle de la plus faible.
            </p>
            <ul className="divide-y divide-border border border-border rounded-md">
              <li className="flex items-center gap-3 px-4 py-3">
                <div className="flex-1">
                  <div className="text-sm font-medium">Windows Hello</div>
                  <div className="text-xs text-textSoft">
                    {methodes.hello
                      ? 'Active : code PIN, visage ou empreinte Windows.'
                      : methodes.hello_disponible && methodes.tpm_disponible
                        ? 'Inactive.'
                        : "Indisponible sur ce poste (Windows Hello non configuré ou pas de TPM)."}
                  </div>
                </div>
                {methodes.hello ? (
                  <button
                    type="button"
                    disabled={derniere}
                    aria-label="Retirer Windows Hello"
                    aria-describedby={derniere ? 'derniere-methode' : undefined}
                    title={derniere ? 'Ajoutez d\'abord une autre méthode de connexion.' : undefined}
                    onClick={() => setAction('retirer-hello')}
                    className="text-sm px-3 py-1.5 border border-border rounded-md hover:bg-surface2 disabled:opacity-50"
                  >
                    Retirer
                  </button>
                ) : methodes.hello_disponible && methodes.tpm_disponible ? (
                  <button
                    type="button"
                    aria-label="Activer Windows Hello"
                    onClick={() => setAction('ajouter-hello')}
                    className="text-sm px-3 py-1.5 border border-accentBorder text-accent rounded-md hover:bg-accentSoft"
                  >
                    Activer
                  </button>
                ) : null}
              </li>
              <li className="flex items-center gap-3 px-4 py-3">
                <div className="flex-1">
                  <div className="text-sm font-medium">Code TOTP (Google Authenticator / Authy)</div>
                  <div className="text-xs text-textSoft">
                    {methodes.totp && methodes.totp_illisible
                      ? 'Inutilisable : fichier du code TOTP illisible. Reconfigurez le code TOTP.'
                      : methodes.totp ? 'Active.' : methodes.tpm_disponible ? 'Inactive.' : 'Indisponible : aucun TPM utilisable.'}
                  </div>
                </div>
                {methodes.totp ? (
                  <>
                    <button
                      type="button"
                      onClick={() => setAction('reconfigurer-totp')}
                      className="text-sm px-3 py-1.5 border border-border rounded-md hover:bg-surface2"
                    >
                      Reconfigurer le code TOTP
                    </button>
                    <button
                      type="button"
                      disabled={derniere}
                      aria-label="Retirer le code TOTP"
                      aria-describedby={derniere ? 'derniere-methode' : undefined}
                      title={derniere ? 'Ajoutez d\'abord une autre méthode de connexion.' : undefined}
                      onClick={() => setAction('retirer-totp')}
                      className="text-sm px-3 py-1.5 border border-border rounded-md hover:bg-surface2 disabled:opacity-50"
                    >
                      Retirer
                    </button>
                  </>
                ) : methodes.tpm_disponible ? (
                  <button
                    type="button"
                    aria-label="Ajouter le code TOTP"
                    onClick={() => setAction('ajouter-totp')}
                    className="text-sm px-3 py-1.5 border border-accentBorder text-accent rounded-md hover:bg-accentSoft"
                  >
                    Ajouter
                  </button>
                ) : null}
              </li>
            </ul>
            {derniere && (
              <p id="derniere-methode" className="text-xs text-textSoft">
                La dernière méthode active ne peut pas être retirée : ajoutez-en d'abord une autre.
              </p>
            )}
          </>
        )}
      </section>

      <section aria-labelledby="parametres-sauvegarde" className="bg-surface border border-border rounded-lg p-5 espace-y-3">
        <h2 id="parametres-sauvegarde" className="text-base font-semibold">Sauvegarde</h2>
        {sauvegarde && (
          <>
            <p className="text-sm">{texteDerniereSauvegarde(sauvegarde)}</p>
            <p className="text-sm text-textSoft">{texteModifications(sauvegarde.modifications)}</p>
            {sauvegarde.rappel && (
              <p role="status" className="text-sm text-warn bg-warnBg border border-warnBorder rounded-md px-3 py-2">
                Pensez à faire une sauvegarde chiffrée (tableau de bord › « Exporter (chiffré) ») et à la
                garder hors de ce poste : sans elle, une panne ou une perte de la clé rend les données irrécupérables.
              </p>
            )}
            {sauvegarde.rappel && (
              <button
                type="button"
                onClick={() => navigate('/')}
                className="text-sm px-3 py-1.5 border border-border rounded-md hover:bg-surface2"
              >
                Aller au tableau de bord
              </button>
            )}
            <p className="text-xs text-textSoft">
              Rappel après 30 jours ou 50 créations, modifications ou suppressions depuis la dernière sauvegarde.
            </p>
          </>
        )}
      </section>

      <CapturesEcran />

      {action && methodes && (
        <Confirmation
          methodes={methodes}
          action={action}
          onConfirme={executer}
          onAnnuler={() => setAction(null)}
        />
      )}
    </div>
  );
}
