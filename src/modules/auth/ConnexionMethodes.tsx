import { useCallback, useEffect, useRef, useState } from 'react';
import { api, type MethodesConnexion } from '../../lib/api';
import { helloErrorMessage, sanitizeTotp, totpErrorMessage } from './authErrors';
import CreationCompteurTpm from './CreationCompteurTpm';

interface Props {
  methodes: MethodesConnexion;
  /**
   * Appelé après une connexion réussie (session ouverte côté Rust). Renvoie `false` si la session
   * n'est finalement pas ouverte (message affiché).
   */
  onSucces: () => void | boolean | Promise<void | boolean>;
}

const MESSAGE_SESSION = "La session n'a pas pu être ouverte. Réessayez ; si l'erreur persiste, relancez PCR Manager.";

/**
 * Connexion par les méthodes actives (lot W2) : bouton Windows Hello et / ou code TOTP. Sert à
 * l'écran de connexion et à l'écran de verrouillage.
 */
export default function ConnexionMethodes({ methodes, onSucces }: Props) {
  const [error, setError] = useState<string | null>(null);
  const [helloEnCours, setHelloEnCours] = useState(false);
  const [code, setCode] = useState('');
  const [totpEnCours, setTotpEnCours] = useState(false);
  const enCoursRef = useRef(false);
  const inputRef = useRef<HTMLInputElement>(null);
  const helloRef = useRef<HTMLButtonElement>(null);
  const derniereMethodeRef = useRef<'hello' | 'totp' | null>(null);
  // Compteur de tentatives du TPM à créer (installation du lot W1 avec code TOTP) : demandé
  // avant la première connexion par code.
  const [compteurCree, setCompteurCree] = useState(false);
  const compteurACreer = methodes.totp && methodes.compteur_totp === 'a_creer' && !compteurCree;

  const finaliser = useCallback(async (): Promise<void> => {
    try {
      const ok = await onSucces();
      if (ok === false) setError(MESSAGE_SESSION);
    } catch {
      setError(MESSAGE_SESSION);
    }
  }, [onSucces]);

  const connexionHello = useCallback(async () => {
    if (enCoursRef.current) return;
    enCoursRef.current = true;
    setHelloEnCours(true);
    setError(null);
    derniereMethodeRef.current = 'hello';
    try {
      await api.connexion.helloLogin();
      await finaliser();
    } catch (e) {
      setError(helloErrorMessage(e));
    } finally {
      enCoursRef.current = false;
      setHelloEnCours(false);
    }
  }, [finaliser]);

  const envoyerCode = useCallback(async (valeur: string) => {
    if (valeur.length !== 6 || enCoursRef.current) return;
    enCoursRef.current = true;
    setTotpEnCours(true);
    setError(null);
    derniereMethodeRef.current = 'totp';
    try {
      await api.totpAuth.login(valeur);
      await finaliser();
    } catch (e) {
      setError(totpErrorMessage(e, 'login'));
      setCode('');
    } finally {
      enCoursRef.current = false;
      setTotpEnCours(false);
    }
  }, [finaliser]);

  // Focus clavier : Windows Hello si actif, sinon le champ du code ; après un échec, la méthode
  // qui vient d'être utilisée (le champ est désactivé pendant la vérification et perd le focus).
  useEffect(() => {
    if (totpEnCours || helloEnCours) return;
    const cible = derniereMethodeRef.current === 'totp' && methodes.totp
      ? inputRef.current
      : (methodes.hello ? helloRef.current : inputRef.current);
    cible?.focus();
  }, [totpEnCours, helloEnCours, methodes.totp, methodes.hello]);

  return (
    <div className="espace-y-4">
      {error && <p role="alert" className="text-danger text-sm text-center">{error}</p>}

      {methodes.hello && (
        <div className="espace-y-2">
          <button
            ref={helloRef}
            type="button"
            onClick={connexionHello}
            disabled={helloEnCours || totpEnCours}
            className="w-full py-3 rounded-lg bg-accent text-white font-semibold text-sm hover:bg-accent/90 transition-colors disabled:opacity-60"
          >
            {helloEnCours ? 'Windows Hello en cours…' : 'Se connecter avec Windows Hello'}
          </button>
          <p className="text-xs text-textSoft text-center">
            Votre code PIN, votre visage ou votre empreinte Windows vous seront demandés.
          </p>
        </div>
      )}

      {methodes.hello && methodes.totp && (
        <div className="text-center text-xs text-textSoft">ou</div>
      )}

      {compteurACreer && (
        <CreationCompteurTpm onCree={() => { setCompteurCree(true); setError(null); }} />
      )}

      {methodes.totp && (
        <div className="espace-y-2">
          <p className="text-sm text-textSoft text-center">
            Saisissez le code à 6 chiffres affiché dans Google Authenticator ou Authy.
          </p>
          <input
            ref={inputRef}
            type="text"
            inputMode="numeric"
            autoComplete="one-time-code"
            pattern="[0-9]*"
            aria-label="Code à 6 chiffres"
            aria-invalid={error ? true : undefined}
            aria-describedby="totp-login-hint"
            value={code}
            onChange={e => {
              const chiffres = sanitizeTotp(e.target.value);
              setCode(chiffres);
              if (chiffres.length > 0) setError(null);
              if (chiffres.length === 6) envoyerCode(chiffres);
            }}
            onKeyDown={e => {
              if (e.key !== 'Enter') return;
              if (code.length < 6) setError('Le code doit comporter 6 chiffres (ex. 482913).');
              else envoyerCode(code);
            }}
            disabled={totpEnCours || helloEnCours}
            placeholder="123456"
            className={`w-full text-center text-3xl tracking-[0.5em] font-mono py-3 px-4 rounded-lg bg-surface2 border text-text placeholder:text-textSoft/50 disabled:opacity-50 focus:outline-hidden focus:ring-2 focus:ring-accent/50 ${error ? 'border-danger' : 'border-border'}`}
          />
          <p id="totp-login-hint" className="text-xs text-textSoft text-center">
            {code.length > 0 && code.length < 6
              ? `${code.length}/6 chiffres — la vérification démarre automatiquement au 6e.`
              : 'Uniquement des chiffres (ex. 482913) ; vous pouvez aussi coller le code.'}
          </p>
          {totpEnCours && (
            <div className="text-center text-textSoft text-sm animate-pulse">Vérification…</div>
          )}
        </div>
      )}
    </div>
  );
}
