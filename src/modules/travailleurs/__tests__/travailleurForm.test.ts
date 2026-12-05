import { describe, it, expect } from 'vitest';
import { normalizeTravailleur, travailleurToValues } from '../travailleurForm';
import type { Travailleur } from '../../../types/domain';

// travailleur_update remplace toutes les colonnes : la fiche doit toujours envoyer les deux
// numéros de dosimétrie, sinon un numéro enregistré depuis l'onglet Habilitation serait effacé.
describe('normalizeTravailleur — numéros de dosimétrie', () => {
  const travailleur = {
    id: 1, etablissement_id: 1, nom: 'Dupont', prenom: 'Jean',
    numero_porteur_dosimetrie_passive: 'P-7', numero_dosimetrie_operationnelle: 'OP-7',
  } as Travailleur;

  it('normalizeTravailleur_ficheAvecNumeros_renvoieLesDeuxNumerosInchanges', () => {
    const valeurs = normalizeTravailleur(travailleurToValues(travailleur));

    expect(valeurs.numeroPorteurDosimetriePassive).toBe('P-7');
    expect(valeurs.numeroDosimetrieOperationnelle).toBe('OP-7');
  });

  it('normalizeTravailleur_numerosVides_clesPresentesANull', () => {
    const valeurs = normalizeTravailleur(travailleurToValues({ ...travailleur, numero_porteur_dosimetrie_passive: null, numero_dosimetrie_operationnelle: '  ' }));

    expect(valeurs).toHaveProperty('numeroPorteurDosimetriePassive', null);
    expect(valeurs).toHaveProperty('numeroDosimetrieOperationnelle', null);
  });
});
