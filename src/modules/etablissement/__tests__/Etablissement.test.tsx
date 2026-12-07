import { describe, it, expect, vi } from 'vitest';
import { renderWithProviders, screen, waitFor, fireEvent } from '../../../test/test-utils';
import Etablissement from '../Etablissement';
import { invoke } from '@tauri-apps/api/core';
import userEvent from '@testing-library/user-event';

const mockEtablissement = {
  id: 1,
  denomination: 'Clinique Saint-Louis',
  statut_juridique: 'SAS',
  siret: '12345678901234',
  adresse: '10 Rue de la Paix',
  code_postal: '75000',
  ville: 'Paris',
  telephone: '0123456789',
  email: 'contact@clinique.fr',
  site_internet: 'https://clinique.fr',
  kbis_chemin: null,
  created_at: '2020-01-01',
  updated_at: '2024-01-01',
};

const mockKbisDoc = {
  id: 1,
  entity_type: 'etablissement',
  entity_id: 1,
  type_document: 'kbis',
  nom_fichier: 'kbis.pdf',
  chemin_relatif: 'documents/uuid.pdf',
  uploaded_at: new Date().toISOString(),
};

vi.mocked(invoke).mockImplementation(async (cmd) => {
  switch (cmd) {
    case 'etablissement_get':
      return mockEtablissement;
    case 'etablissement_update':
      return undefined;
    case 'document_list_for_entity':
      return [];
    case 'document_upload':
      return mockKbisDoc;
    default:
      return undefined;
  }
});

describe('Etablissement', () => {
  it('should display form pre-filled with etablissement data', async () => {
    renderWithProviders(<Etablissement />, { route: '/etablissement' });

    // Wait for the etablissement to load
    await waitFor(() => {
      expect(screen.getByText('Clinique Saint-Louis')).toBeInTheDocument();
    });

    // Check that the denomination is displayed
    expect(screen.getByText('Clinique Saint-Louis')).toBeInTheDocument();

    // Check that the statut juridique is displayed
    expect(screen.getByText('SAS')).toBeInTheDocument();
  });

  it('should pre-fill form fields with correct values when editing', async () => {
    renderWithProviders(<Etablissement />, { route: '/etablissement' });

    // Wait for the etablissement to load
    await waitFor(() => {
      expect(screen.getByText('Clinique Saint-Louis')).toBeInTheDocument();
    });

    // « Modifier » de la section Identification : seule cette section passe en édition.
    fireEvent.click(screen.getByRole('button', { name: 'Modifier — Identification' }));
    await waitFor(() => {
      expect(screen.getByDisplayValue('Clinique Saint-Louis')).toBeInTheDocument();
    });
    expect(screen.queryByDisplayValue('contact@clinique.fr')).not.toBeInTheDocument();

    // Puis la section Coordonnées (rien n'a changé : pas de confirmation).
    fireEvent.click(screen.getByRole('button', { name: 'Modifier — Coordonnées' }));
    await waitFor(() => {
      expect(screen.getByDisplayValue('contact@clinique.fr')).toBeInTheDocument();
    });
    expect(screen.queryByDisplayValue('Clinique Saint-Louis')).not.toBeInTheDocument();
  });

  it('should display K-Bis section with "Charger le PDF" button when no document', async () => {
    renderWithProviders(<Etablissement />, { route: '/etablissement' });

    await waitFor(() => {
      expect(screen.getByText('Clinique Saint-Louis')).toBeInTheDocument();
    });

    // "Charger le PDF" est visible même hors mode édition (une ligne par section : K-Bis,
    // numéro d'enregistrement, inventaire IRSN).
    await waitFor(() => {
      expect(screen.getByRole('button', { name: 'Charger le PDF — K-Bis' })).toBeInTheDocument();
    });

    expect(screen.getByText('Document K-Bis')).toBeInTheDocument();
    expect(screen.getAllByText('Aucun document')).toHaveLength(3);
  });

  it('should display Remplacer and Ouvrir buttons when a KBIS document exists', async () => {
    // Override le mock pour retourner un document KBIS
    vi.mocked(invoke).mockImplementation(async (cmd) => {
      switch (cmd) {
        case 'etablissement_get':
          return mockEtablissement;
        case 'etablissement_update':
          return undefined;
        case 'document_list_for_entity':
          return [mockKbisDoc];
        default:
          return undefined;
      }
    });

    renderWithProviders(<Etablissement />, { route: '/etablissement' });

    await waitFor(() => {
      expect(screen.getByText('Clinique Saint-Louis')).toBeInTheDocument();
    });

    // "Ouvrir" et "Remplacer" sont visibles même hors mode édition
    await waitFor(() => {
      expect(screen.getByText('kbis.pdf')).toBeInTheDocument();
      expect(screen.getByText('Ouvrir')).toBeInTheDocument();
      expect(screen.getByText('Remplacer')).toBeInTheDocument();
    });
  });
  describe('validation du formulaire', () => {
    const setupMock = () => {
      vi.mocked(invoke).mockImplementation(async (cmd) => {
        switch (cmd) {
          case 'etablissement_get':
            return { ...mockEtablissement, siret: '73282932000074', telephone: '0472123456' };
          case 'document_list_for_entity':
            return [];
          default:
            return undefined;
        }
      });
    };

    const ouvrir = async (user: ReturnType<typeof userEvent.setup>, titre: string) =>
      user.click(await screen.findByRole('button', { name: `Modifier — ${titre}` }));

    it("bloque l'envoi et explique quoi corriger (SIRET)", async () => {
      setupMock();
      const user = userEvent.setup();
      renderWithProviders(<Etablissement />, { route: '/etablissement' });
      await ouvrir(user, 'Identification');

      const siret = screen.getByLabelText('Numéro SIRET');
      await user.clear(siret);
      await user.type(siret, '123 456');
      await user.click(screen.getByRole('button', { name: /Enregistrer/ }));

      expect(await screen.findByText(/14 chiffres .*6 saisis/)).toBeInTheDocument();
      expect(vi.mocked(invoke).mock.calls.some(([cmd]) => cmd === 'etablissement_update')).toBe(false);
      // Le focus est placé sur le premier champ en erreur
      expect(document.activeElement).toBe(siret);
    });

    it("bloque l'envoi et explique quoi corriger (email, code postal)", async () => {
      setupMock();
      const user = userEvent.setup();
      renderWithProviders(<Etablissement />, { route: '/etablissement' });
      await ouvrir(user, 'Coordonnées');
      const email = screen.getByLabelText('Email');
      await user.clear(email);
      await user.type(email, 'contact.clinique.fr');
      await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
      expect(await screen.findByText(/Il manque le « @ »/)).toBeInTheDocument();
      expect(document.activeElement).toBe(email);

      // Annuler puis la section Adresse.
      await user.click(screen.getByRole('button', { name: 'Annuler' }));
      await ouvrir(user, 'Adresse');
      const cp = screen.getByLabelText('Code postal');
      await user.clear(cp);
      await user.type(cp, '750');
      await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
      expect(await screen.findByText(/5 chiffres\. Ex\. 75015\./)).toBeInTheDocument();
      expect(vi.mocked(invoke).mock.calls.some(([cmd]) => cmd === 'etablissement_update')).toBe(false);
    });

    it('SIRET à 11 chiffres : message « 14 chiffres … 11 saisis » + bandeau récapitulatif, exemple valide affiché', async () => {
      setupMock();
      const user = userEvent.setup();
      renderWithProviders(<Etablissement />, { route: '/etablissement' });
      await ouvrir(user, 'Identification');

      expect(screen.getByText('14 chiffres, espaces acceptés. Ex. 732 829 320 00074')).toBeInTheDocument();

      const siret = screen.getByLabelText('Numéro SIRET');
      await user.clear(siret);
      await user.type(siret, '732 829 320 0');
      await user.click(screen.getByRole('button', { name: /Enregistrer/ }));

      expect(await screen.findByText(/Le SIRET doit comporter exactement 14 chiffres .* — 10 saisis\./)).toBeInTheDocument();
      await user.type(siret, '0');
      expect(await screen.findByText(/14 chiffres .* — 11 saisis\./)).toBeInTheDocument();
      expect(screen.getByText('Certains champs sont à corriger : voir les messages en rouge sous les champs.')).toBeInTheDocument();
      expect(siret).toHaveAttribute('aria-invalid', 'true');
      expect(vi.mocked(invoke).mock.calls.some(([cmd]) => cmd === 'etablissement_update')).toBe(false);
    });

    it('SIRET : clé de Luhn incorrecte expliquée, lettres ignorées, mise en forme à la sortie du champ', async () => {
      setupMock();
      const user = userEvent.setup();
      renderWithProviders(<Etablissement />, { route: '/etablissement' });
      await ouvrir(user, 'Identification');

      const siret = screen.getByLabelText('Numéro SIRET');
      await user.clear(siret);
      await user.type(siret, '73282932000075');
      await user.tab();
      expect(await screen.findByText(/clé de contrôle incorrecte/)).toBeInTheDocument();

      await user.clear(siret);
      await user.type(siret, '7328a2932000074');
      expect(siret).toHaveValue('73282932000074');
      await user.tab();
      expect(siret).toHaveValue('732 829 320 00074');
      expect(screen.queryByText(/clé de contrôle incorrecte/)).not.toBeInTheDocument();
    });

    it("exige la dénomination et efface l'erreur dès la correction", async () => {
      setupMock();
      const user = userEvent.setup();
      renderWithProviders(<Etablissement />, { route: '/etablissement' });
      await ouvrir(user, 'Identification');

      const denom = screen.getByLabelText(/Dénomination/);
      await user.clear(denom);
      await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
      expect(await screen.findByText(/La dénomination est obligatoire/)).toBeInTheDocument();

      await user.type(denom, 'Clinique du Parc');
      await waitFor(() => {
        expect(screen.queryByText(/La dénomination est obligatoire/)).not.toBeInTheDocument();
      });
    });

    it('normalise les valeurs avant envoi (SIRET sans espace, email en minuscules, téléphone formaté)', async () => {
      setupMock();
      const user = userEvent.setup();
      renderWithProviders(<Etablissement />, { route: '/etablissement' });
      await ouvrir(user, 'Coordonnées');

      const email = screen.getByLabelText('Email');
      await user.clear(email);
      await user.type(email, '  Contact@Clinique.FR ');
      await user.click(screen.getByRole('button', { name: /Enregistrer/ }));

      await waitFor(() => {
        const call = vi.mocked(invoke).mock.calls.find(([cmd]) => cmd === 'etablissement_update');
        expect(call).toBeDefined();
        expect(call![1]).toMatchObject({
          siret: '73282932000074',
          email: 'contact@clinique.fr',
          telephone: '04 72 12 34 56',
        });
      });
    });

    it('affiche une erreur backend compréhensible', async () => {
      vi.mocked(invoke).mockImplementation(async (cmd) => {
        switch (cmd) {
          case 'etablissement_get':
            return { ...mockEtablissement, siret: null };
          case 'document_list_for_entity':
            return [];
          case 'etablissement_update':
            throw 'database is locked';
          default:
            return undefined;
        }
      });
      const user = userEvent.setup();
      renderWithProviders(<Etablissement />, { route: '/etablissement' });
      await ouvrir(user, 'Identification');
      await user.click(screen.getByRole('button', { name: /Enregistrer/ }));
      expect(await screen.findByText(/Impossible d'enregistrer l'établissement : la base de données est occupée/)).toBeInTheDocument();
    });
  });
});
