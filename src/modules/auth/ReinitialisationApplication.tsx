import { useCallback, useEffect, useRef, useState } from 'react';
import { createPortal } from 'react-dom';
import { api } from '../../lib/api';
import { getErrorMessage } from '../../lib/errors';
import { MOT_CONFIRMATION, confirmationValide } from './reinitialisation';

/** Recharge l'application : elle repart en première configuration (rien ne reste en mémoire). */
function recharger(): void {
  window.location.reload();
}

/**
 * « Code perdu ? Réinitialiser l'application » (lot L, décision du 06/12/2026) : action discrète
 * de l'écran de connexion (et de l'écran de démarrage bloqué) qui efface TOUTES les données du
 * Mac après une confirmation forte (mot EFFACER à saisir), puis revient à la première
 * configuration. Aucune authentification : la confirmation évite seulement une erreur.
 */
export default function ReinitialisationApplication({ onTerminee = recharger }: { onTerminee?: () => void }) {
  const [ouvert, setOuvert] = useState(false);
  const [mot, setMot] = useState('');
  const [enCours, setEnCours] = useState(false);
  const [erreur, setErreur] = useState<string | null>(null);
  const champRef = useRef<HTMLInputElement>(null);
  const declencheurRef = useRef<HTMLButtonElement>(null);
  const dialogueRef = useRef<HTMLDivElement>(null);

  const fermer = useCallback(() => {
    if (enCours) return;
    setOuvert(false);
    setMot('');
    setErreur(null);
    declencheurRef.current?.focus();
  }, [enCours]);

  useEffect(() => {
    if (ouvert) champRef.current?.focus();
  }, [ouvert]);

  // Après un échec, le champ était désactivé (focus perdu) : on le reprend pour réessayer au clavier.
  useEffect(() => {
    if (ouvert && erreur && !enCours) champRef.current?.focus();
  }, [ouvert, erreur, enCours]);

  // Fenêtre modale : le reste de la page est masqué aux lecteurs d'écran tant qu'elle est ouverte.
  useEffect(() => {
    if (!ouvert) return;
    const racine = document.getElementById('root');
    if (!racine) return;
    racine.setAttribute('aria-hidden', 'true');
    return () => racine.removeAttribute('aria-hidden');
  }, [ouvert]);

  // Fenêtre modale : Échap ferme (où que soit le focus) et Tab reste dans la fenêtre, pour ne
  // jamais atteindre l'écran de connexion dessous (déverrouillage, code) pendant l'effacement.
  useEffect(() => {
    if (!ouvert) return;
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') {
        e.preventDefault();
        fermer();
        return;
      }
      if (e.key !== 'Tab' || !dialogueRef.current) return;
      const focusables = Array.prototype.slice.call(
        dialogueRef.current.querySelectorAll('button:not([disabled]), input:not([disabled])'),
      ) as HTMLElement[];
      if (focusables.length === 0) {
        e.preventDefault();
        return;
      }
      const premier = focusables[0];
      const dernier = focusables[focusables.length - 1];
      const actif = document.activeElement;
      const dedans = actif instanceof Node && dialogueRef.current.contains(actif);
      if (e.shiftKey && (actif === premier || !dedans)) {
        e.preventDefault();
        dernier.focus();
      } else if (!e.shiftKey && (actif === dernier || !dedans)) {
        e.preventDefault();
        premier.focus();
      }
    };
    document.addEventListener('keydown', onKeyDown);
    return () => document.removeEventListener('keydown', onKeyDown);
  }, [ouvert, fermer]);

  const valider = useCallback(async () => {
    if (!confirmationValide(mot) || enCours) return;
    setEnCours(true);
    setErreur(null);
    try {
      await api.reinitialisation.executer(mot);
      onTerminee();
    } catch (e) {
      setErreur(getErrorMessage(e));
      setEnCours(false);
    }
  }, [mot, enCours, onTerminee]);

  const pret = confirmationValide(mot);

  return (
    <>
      <div className="text-center">
        <button
          ref={declencheurRef}
          type="button"
          onClick={() => setOuvert(true)}
          className="text-xs text-textSoft underline underline-offset-2 hover:text-text transition-colors"
        >
          Code perdu ? Réinitialiser l'application
        </button>
      </div>

      {ouvert && createPortal(
        <div style={{ marginTop: 0 }} className="fixed inset-0 z-50 flex items-center justify-center bg-black/60 backdrop-blur-sm p-4">
          <div
            ref={dialogueRef}
            role="alertdialog"
            aria-modal="true"
            aria-labelledby="reinit-titre"
            aria-describedby="reinit-description"
            className="max-w-md w-full max-h-[92vh] overflow-y-auto rounded-xl border border-border bg-surface shadow-2xl p-6 space-y-4 text-left"
          >
            <h2 id="reinit-titre" className="text-lg font-bold text-danger">
              Effacer toutes les données de PCR Manager ?
            </h2>
            <div id="reinit-description" className="space-y-2 text-sm text-text">
              <p>
                <strong>Toutes les données enregistrées sur ce poste seront effacées définitivement</strong> :
                établissements, travailleurs, suivi médical et aptitudes, dosimétrie, formations et
                évaluations, appareils, contrôles et maintenances, documents joints, ainsi que le code
                d'accès et la protection configurés.
              </p>
              <p>
                Cette action est <strong>irréversible</strong>. Seule une sauvegarde chiffrée réalisée
                auparavant (avec son code) permettra de retrouver les données.
              </p>
              <p className="text-textSoft">
                PCR Manager reviendra ensuite à la première configuration, comme après une installation neuve.
              </p>
            </div>

            <form
              className="space-y-3"
              onSubmit={e => { e.preventDefault(); void valider(); }}
            >
              <label htmlFor="reinit-mot" className="block text-sm font-medium text-text">
                Pour confirmer, saisissez <strong>{MOT_CONFIRMATION}</strong> (en majuscules)
              </label>
              <input
                id="reinit-mot"
                ref={champRef}
                type="text"
                autoComplete="off"
                autoCapitalize="characters"
                spellCheck={false}
                value={mot}
                onChange={e => { setMot(e.target.value); setErreur(null); }}
                disabled={enCours}
                placeholder={MOT_CONFIRMATION}
                className="w-full py-2 px-3 rounded-lg bg-surface2 border border-border text-text font-mono placeholder:text-textSoft/50 disabled:opacity-50 focus:outline-none focus:ring-2 focus:ring-danger/50"
              />
              {mot.trim() !== '' && !pret && !enCours && (
                <p className="text-textSoft text-xs">Saisissez exactement {MOT_CONFIRMATION}, en majuscules.</p>
              )}
              {enCours && (
                <p role="status" className="text-textSoft text-xs">
                  Effacement en cours. macOS peut demander l'accès au trousseau : si une fenêtre est cachée, utilisez Cmd+Tab pour l'afficher.
                </p>
              )}
              {erreur && <p role="alert" className="text-danger text-sm whitespace-pre-line">{erreur}</p>}
              <div className="flex justify-end gap-2 pt-1">
                <button
                  type="button"
                  onClick={fermer}
                  disabled={enCours}
                  className="px-4 py-2 rounded-lg border border-border text-sm text-text hover:bg-surfaceHover disabled:opacity-50 transition-colors"
                >
                  Annuler
                </button>
                <button
                  type="submit"
                  disabled={!pret || enCours}
                  className="px-4 py-2 rounded-lg bg-danger text-white text-sm font-semibold hover:bg-danger/90 disabled:opacity-40 disabled:cursor-not-allowed transition-colors"
                >
                  {enCours ? 'Effacement en cours…' : 'Tout effacer définitivement'}
                </button>
              </div>
            </form>
          </div>
        </div>,
        document.body,
      )}
    </>
  );
}
