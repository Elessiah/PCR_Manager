import { useState, useEffect, useCallback } from 'react';
import { useNavigate } from 'react-router';
import { toast } from 'sonner';
import { api, type MethodesConnexion } from '../../lib/api';
import { useAuth } from '../../context/AuthContext';
import { helloErrorMessage } from './authErrors';
import ConnexionMethodes from './ConnexionMethodes';
import ReinitialisationApplication from './ReinitialisationApplication';

type Mode = 'loading' | 'connexion' | 'setup' | 'erreur';

/**
 * Connexion (lot W2, Windows) : Windows Hello et / ou code TOTP selon les méthodes actives.
 * Premier lancement (aucune méthode) : choix « Windows Hello (recommandé) » puis « Code TOTP » ;
 * sans Windows Hello utilisable, explication et code TOTP seul.
 */
export default function LoginPage() {
  const navigate = useNavigate();
  const { confirmAuth } = useAuth();

  const [mode, setMode] = useState<Mode>('loading');
  const [methodes, setMethodes] = useState<MethodesConnexion | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [activating, setActivating] = useState(false);

  useEffect(() => {
    api.connexion.methodes()
      .then(m => {
        setMethodes(m);
        setMode(m.hello || m.totp ? 'connexion' : 'setup');
      })
      .catch(() => setMode('erreur'));
  }, []);

  const apresConnexion = useCallback(async (): Promise<boolean> => {
    const ok = await confirmAuth();
    if (ok) navigate('/', { replace: true });
    return ok;
  }, [confirmAuth, navigate]);

  const activerHello = useCallback(async () => {
    setActivating(true);
    setError(null);
    let active = false;
    try {
      const nonAtteste = await api.connexion.helloActiver();
      active = true;
      if (nonAtteste) {
        // Toast : la page se ferme juste après, un message local ne serait jamais vu.
        toast.warning("Windows Hello est activé, mais l'attestation de la clé par la puce de sécurité n'a pas pu être vérifiée ; la clé de la base reste aussi protégée par le TPM.");
      }
      if (!(await apresConnexion())) {
        setError("Windows Hello est activé, mais la session n'a pas pu être ouverte. Relancez PCR Manager et connectez-vous avec Windows Hello.");
      }
    } catch (e) {
      setError(active
        ? "Windows Hello est activé, mais la session n'a pas pu être ouverte. Relancez PCR Manager et connectez-vous avec Windows Hello."
        : helloErrorMessage(e));
    } finally {
      setActivating(false);
    }
  }, [apresConnexion]);

  if (mode === 'loading') {
    return (
      <div className="min-h-screen bg-bg flex items-center justify-center">
        <div className="text-textSoft text-sm">Chargement…</div>
      </div>
    );
  }

  const helloPossible = !!methodes && methodes.hello_disponible && methodes.tpm_disponible;

  return (
    <div className="min-h-screen bg-bg flex items-center justify-center p-4">
      <div className="bg-surface border border-border rounded-xl shadow-xl w-full max-w-sm p-8 espace-y-6">

        <div className="text-center espace-y-1">
          <div className="text-2xl font-bold text-text">PCR Manager</div>
          <div className="text-textSoft text-sm">
            {mode === 'setup' ? 'Configuration initiale' : 'Connexion'}
          </div>
        </div>

        {mode === 'erreur' && (
          <p role="alert" className="text-danger text-sm text-center">
            Impossible de connaître les méthodes de connexion. Relancez PCR Manager.
          </p>
        )}

        {mode === 'connexion' && methodes && (
          <ConnexionMethodes methodes={methodes} onSucces={apresConnexion} />
        )}

        {mode === 'setup' && methodes && (
          <div className="espace-y-4">
            {activating ? (
              <div className="text-center py-4 text-textSoft text-sm animate-pulse">
                Activation de Windows Hello en cours…
              </div>
            ) : (
              <>
                <p className="text-sm text-textSoft text-center">
                  Choisissez comment protéger l'accès à vos données.
                </p>
                {error && <p role="alert" className="text-danger text-sm text-center">{error}</p>}
                {helloPossible ? (
                  <>
                    <button
                      onClick={activerHello}
                      className="w-full py-3 rounded-lg bg-accent text-white font-semibold text-sm hover:bg-accent/90 transition-colors"
                    >
                      Windows Hello (recommandé)
                    </button>
                    <p className="text-xs text-textSoft text-center -mt-2">
                      Votre code PIN, votre visage ou votre empreinte Windows seront demandés à chaque ouverture.
                    </p>
                  </>
                ) : (
                  <p className="text-sm text-warn text-center">
                    {methodes.tpm_disponible
                      ? "Windows Hello n'est pas configuré sur ce poste (Paramètres Windows › Comptes › Options de connexion). Vous pouvez utiliser le code TOTP."
                      : "Ce poste n'a pas de puce de sécurité (TPM) utilisable : ni Windows Hello ni le code TOTP ne peuvent protéger la clé de la base. Activez le TPM dans le BIOS ou contactez le service informatique."}
                  </p>
                )}
                {methodes.tpm_disponible && (
                  <button
                    onClick={() => navigate('/totp-setup')}
                    className="w-full py-2 text-sm text-textSoft hover:text-text transition-colors border border-border rounded-lg"
                  >
                    Code TOTP (Google Authenticator / Authy)
                  </button>
                )}
              </>
            )}
          </div>
        )}

        {/* ── Réinitialisation complète (tous les modes) ── */}
        <ReinitialisationApplication />

      </div>
    </div>
  );
}
