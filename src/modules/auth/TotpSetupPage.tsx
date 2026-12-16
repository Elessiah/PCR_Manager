import { useState, useEffect, useCallback, useRef } from 'react';
import { useLocation, useNavigate } from 'react-router';
import { api } from '../../lib/api';
import { useAuth } from '../../context/AuthContext';
import { QrCode } from '../../components/ui/QrCode';
import { sanitizeTotp, totpErrorMessage } from './authErrors';
import CreationCompteurTpm from './CreationCompteurTpm';

type Step = 'loading' | 'compteur' | 'scan' | 'confirm' | 'error';

export default function TotpSetupPage() {
  const navigate = useNavigate();
  const { confirmAuth } = useAuth();
  // Ouverte depuis les Paramètres (ajout ou reconfiguration du code) : retour aux Paramètres.
  const retour = (useLocation().state as { retour?: string } | null)?.retour;

  const [step, setStep]       = useState<Step>('loading');
  const [qrUri, setQrUri]     = useState('');
  const [code, setCode]       = useState('');
  const [verifying, setVerifying] = useState(false);
  const [error, setError]     = useState<string | null>(null);
  const codeInputRef = useRef<HTMLInputElement>(null);

  const demarrer = useCallback(() => {
    setStep('loading');
    api.totpAuth.setupStart()
      .then(uri => { setQrUri(uri); setStep('scan'); })
      .catch(e => {
        // Compteur absent (état non lu plus tôt) : proposer sa création plutôt qu'une impasse.
        if (/n'est pas encore créé/.test(String(e))) { setStep('compteur'); return; }
        setError(totpErrorMessage(e, 'setup'));
        setStep('error');
      });
  }, []);

  // Compteur de tentatives du TPM pas encore créé : explication puis confirmation de Windows
  // avant le QR code (sinon le code scanné ne pourrait pas être vérifié). Tout autre état est
  // vérifié par `totp_setup_start` (message clair en cas de problème).
  useEffect(() => {
    let annule = false;
    api.connexion.methodes()
      .then(m => {
        if (annule) return;
        if (m.compteur_totp === 'a_creer') setStep('compteur');
        else demarrer();
      })
      .catch(() => { if (!annule) demarrer(); });
    return () => { annule = true; };
  }, [demarrer]);

  const submitCode = useCallback(async (codeValue: string) => {
    if (codeValue.length !== 6) return;
    setVerifying(true);
    setError(null);
    try {
      await api.totpAuth.setupConfirm(codeValue);
      const ok = await confirmAuth();
      if (ok) navigate(retour ?? '/', { replace: true });
      else navigate('/login', { replace: true });
    } catch (e) {
      setError(totpErrorMessage(e, 'setup'));
      setCode('');
    } finally {
      setVerifying(false);
    }
  }, [confirmAuth, navigate, retour]);

  const handleCodeInput = useCallback((value: string) => {
    const digits = sanitizeTotp(value);
    setCode(digits);
    if (digits.length > 0) setError(null);
    if (digits.length === 6) submitCode(digits);
  }, [submitCode]);

  // Après une erreur, le champ (désactivé pendant la vérification) reprend le focus.
  useEffect(() => {
    if (!verifying && step === 'scan') codeInputRef.current?.focus();
  }, [verifying, step]);

  if (step === 'loading') {
    return (
      <div className="min-h-screen bg-bg flex items-center justify-center">
        <div className="text-textSoft text-sm">Génération du secret…</div>
      </div>
    );
  }

  if (step === 'compteur') {
    return (
      <div className="min-h-screen bg-bg flex items-center justify-center p-4">
        <div className="bg-surface border border-border rounded-xl shadow-xl w-full max-w-sm p-8 espace-y-4">
          <div className="text-center text-2xl font-bold text-text">Configuration TOTP</div>
          <CreationCompteurTpm
            onCree={demarrer}
            onAnnuler={() => navigate(retour ?? '/login', { replace: true })}
          />
        </div>
      </div>
    );
  }

  if (step === 'error') {
    return (
      <div className="min-h-screen bg-bg flex items-center justify-center p-4">
        <div className="bg-surface border border-border rounded-xl shadow-xl w-full max-w-sm p-8 espace-y-4 text-center">
          <p className="text-danger text-sm">{error}</p>
          <button
            onClick={() => navigate(retour ?? '/login', { replace: true })}
            className="w-full py-2 text-sm text-textSoft hover:text-text transition-colors"
          >
            Retour
          </button>
        </div>
      </div>
    );
  }

  return (
    <div className="min-h-screen bg-bg flex items-center justify-center p-4">
      <div className="bg-surface border border-border rounded-xl shadow-xl w-full max-w-sm p-8 espace-y-6">

        <div className="text-center espace-y-1">
          <div className="text-2xl font-bold text-text">Configuration TOTP</div>
          <div className="text-textSoft text-sm">Google Authenticator / Authy</div>
        </div>

        {/* QR code */}
        <div className="espace-y-3">
          <div className="flex justify-center">
            <div className="bg-white p-3 rounded-xl shadow-xs">
              <QrCode data={qrUri} size={200} />
            </div>
          </div>
          <p className="text-xs text-textSoft text-center">
            Scannez ce QR code avec <strong>Google Authenticator</strong> ou <strong>Authy</strong>.
            <br />Un code à 6 chiffres apparaîtra, renouvelé toutes les 30 secondes.
          </p>
        </div>

        {/* Code de confirmation */}
        <div className="espace-y-3">
          <p className="text-sm text-textSoft text-center">
            Entrez le code affiché pour confirmer la configuration.
          </p>
          {error && <p role="alert" className="text-danger text-sm text-center">{error}</p>}
          <input
            ref={codeInputRef}
            type="text"
            inputMode="numeric"
            autoComplete="one-time-code"
            pattern="[0-9]*"
            aria-label="Code à 6 chiffres"
            aria-invalid={error ? true : undefined}
            aria-describedby="totp-setup-hint"
            value={code}
            onChange={e => handleCodeInput(e.target.value)}
            onKeyDown={e => {
              if (e.key !== 'Enter') return;
              if (code.length < 6) setError('Le code doit comporter 6 chiffres (ex. 482913).');
              else submitCode(code);
            }}
            disabled={verifying}
            placeholder="123456"
            autoFocus
            className={`w-full text-center text-3xl tracking-[0.5em] font-mono py-3 px-4 rounded-lg bg-surface2 border text-text placeholder:text-textSoft/50 disabled:opacity-50 focus:outline-hidden focus:ring-2 focus:ring-accent/50 ${error ? 'border-danger' : 'border-border'}`}
          />
          <p id="totp-setup-hint" className="text-xs text-textSoft text-center">
            {code.length > 0 && code.length < 6
              ? `${code.length}/6 chiffres`
              : 'Uniquement des chiffres (ex. 482913) ; vous pouvez aussi coller le code.'}
          </p>
          <button
            onClick={() => submitCode(code)}
            disabled={code.length !== 6 || verifying}
            className="w-full py-3 rounded-lg bg-accent text-white font-semibold text-sm hover:bg-accent/90 disabled:opacity-40 disabled:cursor-not-allowed transition-colors"
          >
            {verifying ? 'Vérification…' : 'Confirmer'}
          </button>
        </div>

        <button
          onClick={() => navigate('/login', { replace: true })}
          className="w-full py-2 text-xs text-textSoft hover:text-text transition-colors"
        >
          Annuler
        </button>

      </div>
    </div>
  );
}
