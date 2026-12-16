// Messages d'erreur des écrans d'authentification (TOTP, Keychain macOS),
// reformulés pour dire à l'utilisateur quoi faire.
import { getErrorMessage } from '../../lib/errors';

function rawMessage(err: unknown): string {
  if (typeof err === 'string') return err;
  if (err instanceof Error) return err.message;
  if (err && typeof err === 'object' && 'message' in err && typeof (err as { message: unknown }).message === 'string') {
    return (err as { message: string }).message;
  }
  return '';
}

export const TOTP_INVALID_MESSAGE =
  'Code incorrect ou expiré. Le code change toutes les 30 secondes : saisissez celui affiché en ce moment dans '
  + 'Google Authenticator / Authy. Si l\'erreur se répète, vérifiez que la date et l\'heure de ce poste sont réglées automatiquement (Paramètres Windows › Heure et langue).';

/** Erreur de saisie d'un code TOTP (connexion ou confirmation de configuration). */
export function totpErrorMessage(err: unknown, context: 'login' | 'setup' = 'login'): string {
  const m = rawMessage(err);
  if (/code totp invalide|invalid code|code invalide/i.test(m)) {
    return context === 'setup'
      ? `${TOTP_INVALID_MESSAGE} Assurez-vous d'avoir scanné le QR code affiché ci-dessus (et non un ancien).`
      : TOTP_INVALID_MESSAGE;
  }
  if (/trop de tentatives/i.test(m)) {
    return 'Trop de tentatives incorrectes. Patientez environ une minute, puis saisissez le nouveau code affiché dans votre application.';
  }
  if (/secret totp non trouv|secret totp invalide/i.test(m)) {
    return 'La configuration Google Authenticator / Authy est introuvable ou endommagée. Revenez à l\'écran précédent et reconfigurez-la en scannant un nouveau QR code.';
  }
  if (/déjà configuré/i.test(m)) {
    return 'Une protection est déjà configurée sur ce poste. Revenez à l\'écran de connexion et déverrouillez l\'application avec la méthode existante.';
  }
  // Compteur de tentatives du TPM (lot W2) : message Rust déjà rédigé pour l'utilisateur.
  if (/puce de sécurité \(TPM\)|confirmation de Windows/i.test(m)) return m;
  return getErrorMessage(err, context === 'setup' ? 'La configuration a échoué' : 'La connexion a échoué');
}

/** Erreur du déverrouillage / de l'activation par le Keychain macOS. */
export function macAuthErrorMessage(err: unknown, context: 'unlock' | 'activate' = 'unlock'): string {
  const m = rawMessage(err);
  if (/non disponible sur cette plateforme/i.test(m)) {
    return 'Le déverrouillage par le Keychain n\'est pas disponible sur cet ordinateur. Utilisez Google Authenticator / Authy.';
  }
  if (/annul|cancel|déchiffrement ecies|user canceled|-128/i.test(m)) {
    return context === 'unlock'
      ? 'Déverrouillage annulé ou refusé. Cliquez à nouveau sur « Déverrouiller » puis saisissez votre mot de passe de session macOS (ou utilisez Touch ID).'
      : 'Activation annulée ou refusée. Cliquez à nouveau sur le bouton puis saisissez votre mot de passe de session macOS (ou utilisez Touch ID).';
  }
  if (/clé secure enclave non trouvée|clé db invalide|lecture bundle/i.test(m)) {
    return 'La clé de déverrouillage de ce Mac est introuvable ou endommagée. Fermez puis relancez l\'application ; si le problème persiste, restaurez vos données depuis un export chiffré.';
  }
  return getErrorMessage(err, context === 'unlock' ? 'Le déverrouillage a échoué' : 'L\'activation a échoué');
}

/** Erreur de la création du compteur de tentatives du TPM (confirmation de Windows) — lot W2. */
export function compteurErrorMessage(err: unknown): string {
  const m = rawMessage(err);
  if (/puce de sécurité \(TPM\)|confirmation de Windows|Authentification requise/i.test(m)) return m;
  return getErrorMessage(err, 'La création du compteur a échoué');
}

/** Ne garde que les chiffres (collage « 123 456 » accepté), 6 au maximum. */
export function sanitizeTotp(value: string): string {
  return value.replace(/\D/g, '').slice(0, 6);
}

/** Erreur de Windows Hello / du TPM (connexion, activation, confirmation) — lot W2. */
export function helloErrorMessage(err: unknown): string {
  const m = rawMessage(err);
  if (/annul/i.test(m)) {
    return 'Windows Hello a été annulé. Cliquez à nouveau sur le bouton, puis saisissez votre code PIN Windows (ou utilisez votre visage ou votre empreinte).';
  }
  if (/EFFACER|ne peut plus être déchiffrée|logicielle|TPM|au moins une méthode|Confirmez/i.test(m)) {
    return m;
  }
  return getErrorMessage(err, 'Windows Hello a échoué');
}
