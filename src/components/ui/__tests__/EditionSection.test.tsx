import { describe, it, expect, vi, beforeEach } from 'vitest';
import React, { useState } from 'react';
import userEvent from '@testing-library/user-event';
import { Link, useLocation, useNavigate } from 'react-router';
import { renderWithProviders, screen, waitFor } from '../../../test/test-utils';
import { EditionSectionsProvider, SectionEditable, demanderNavigation, useEditionSections } from '../EditionSection';

// Section de test : un champ texte, valeur enregistrée « A » (ou « B »).
function SectionTest({ id, titre, initial, onSave }: { id: string; titre: string; initial: string; onSave: (v: string) => void }) {
  const { active, terminer } = useEditionSections();
  const enEdition = active === id;
  const [valeur, setValeur] = useState(initial);
  React.useEffect(() => { if (!enEdition) setValeur(initial); }, [enEdition, initial]);
  return (
    <SectionEditable
      id={id}
      titre={titre}
      premierChamp={`champ-${id}`}
      modifie={enEdition && valeur !== initial}
      onEnregistrer={() => { onSave(valeur); terminer(id); }}
    >
      {enEdition
        ? <input id={`champ-${id}`} aria-label={`Champ ${titre}`} value={valeur} onChange={e => setValeur(e.target.value)} />
        : <span>{`Lecture ${titre} : ${initial}`}</span>}
    </SectionEditable>
  );
}

function Emplacement() {
  return <div data-testid="emplacement">{useLocation().pathname}</div>;
}

// Comme les actions de la cloche (Topbar) : navigation par navigate(), hors du fournisseur.
function BoutonNavigate() {
  const navigate = useNavigate();
  return <button type="button" onClick={() => { if (demanderNavigation('/cloche')) navigate('/cloche'); }}>Action cloche</button>;
}

function Page({ onSave = vi.fn() }: { onSave?: (v: string) => void }) {
  return (
    <>
    <BoutonNavigate />
    <EditionSectionsProvider>
      <Link to="/ailleurs">Aller ailleurs</Link>
      <Emplacement />
      <SectionTest id="un" titre="Section un" initial="A" onSave={onSave} />
      <SectionTest id="deux" titre="Section deux" initial="B" onSave={onSave} />
    </EditionSectionsProvider>
    </>
  );
}

const modifier = (titre: string) => screen.getByRole('button', { name: `Modifier — ${titre}` });

describe('SectionEditable — édition en place', () => {
  beforeEach(() => vi.clearAllMocks());

  it('EditionSection_modifier_onlyThatSectionEditable_focusFirstField', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Page />, { route: '/page' });
    await user.click(modifier('Section un'));
    const champ = screen.getByLabelText('Champ Section un');
    await waitFor(() => expect(document.activeElement).toBe(champ));
    expect(screen.queryByLabelText('Champ Section deux')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Modifier — Section deux' })).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Modifier — Section un' })).not.toBeInTheDocument();
  });

  it('EditionSection_otherSectionWhenNotDirty_switchesDirectly', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Page />, { route: '/page' });
    await user.click(modifier('Section un'));
    await user.click(modifier('Section deux'));
    expect(screen.getByLabelText('Champ Section deux')).toBeInTheDocument();
    expect(screen.queryByLabelText('Champ Section un')).not.toBeInTheDocument();
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    await waitFor(() => expect(document.activeElement).toBe(screen.getByLabelText('Champ Section deux')));
  });

  it('EditionSection_otherSectionWhenDirty_guardContinueKeepsInput', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Page />, { route: '/page' });
    await user.click(modifier('Section un'));
    await user.type(screen.getByLabelText('Champ Section un'), 'Z');
    await user.click(modifier('Section deux'));

    const alerte = screen.getByRole('alert');
    expect(alerte).toHaveTextContent('Les modifications de « Section un » ne sont pas enregistrées.');
    expect(screen.queryByLabelText('Champ Section deux')).not.toBeInTheDocument();
    await waitFor(() => expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Abandonner et modifier « Section deux »' })));

    await user.click(screen.getByRole('button', { name: 'Continuer la saisie' }));
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.getByLabelText('Champ Section un')).toHaveValue('AZ');
    // Le bouton cliqué disparaît : le focus revient au champ (pas perdu sur le body).
    await waitFor(() => expect(document.activeElement).toBe(screen.getByLabelText('Champ Section un')));
  });

  it('EditionSection_otherSectionWhenDirty_abandonOpensOtherAndDropsInput', async () => {
    const onSave = vi.fn();
    const user = userEvent.setup();
    renderWithProviders(<Page onSave={onSave} />, { route: '/page' });
    await user.click(modifier('Section un'));
    await user.type(screen.getByLabelText('Champ Section un'), 'Z');
    await user.click(modifier('Section deux'));
    await user.click(screen.getByRole('button', { name: 'Abandonner et modifier « Section deux »' }));

    expect(screen.getByLabelText('Champ Section deux')).toBeInTheDocument();
    expect(screen.getByText('Lecture Section un : A')).toBeInTheDocument();
    expect(onSave).not.toHaveBeenCalled();
  });

  it('EditionSection_escapeInGuard_returnsToInput', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Page />, { route: '/page' });
    await user.click(modifier('Section un'));
    await user.type(screen.getByLabelText('Champ Section un'), 'Z');
    await user.click(modifier('Section deux'));
    await waitFor(() => expect(document.activeElement).toBe(screen.getByRole('button', { name: 'Abandonner et modifier « Section deux »' })));
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('alert')).not.toBeInTheDocument();
    expect(screen.getByLabelText('Champ Section un')).toHaveValue('AZ');
    await waitFor(() => expect(document.activeElement).toBe(screen.getByLabelText('Champ Section un')));
  });

  it('EditionSection_header_keepsMinHeightWhenModifierHidden', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Page />, { route: '/page' });
    const entete = () => screen.getByRole('region', { name: 'Section un' }).firstElementChild as HTMLElement;
    expect(entete().className).toContain('min-h-[65px]');
    await user.click(modifier('Section un'));
    expect(entete().className).toContain('min-h-[65px]');
  });

  it('EditionSection_escape_cancelsAndFocusesModifier', async () => {
    const onSave = vi.fn();
    const user = userEvent.setup();
    renderWithProviders(<Page onSave={onSave} />, { route: '/page' });
    await user.click(modifier('Section un'));
    await user.type(screen.getByLabelText('Champ Section un'), 'Z');
    await user.keyboard('{Escape}');
    expect(screen.queryByLabelText('Champ Section un')).not.toBeInTheDocument();
    await waitFor(() => expect(document.activeElement).toBe(modifier('Section un')));
    expect(onSave).not.toHaveBeenCalled();
  });

  it('EditionSection_enter_savesAndFocusesModifier', async () => {
    const onSave = vi.fn();
    const user = userEvent.setup();
    renderWithProviders(<Page onSave={onSave} />, { route: '/page' });
    await user.click(modifier('Section deux'));
    await user.type(screen.getByLabelText('Champ Section deux'), 'X{Enter}');
    expect(onSave).toHaveBeenCalledWith('BX');
    await waitFor(() => expect(document.activeElement).toBe(modifier('Section deux')));
  });

  it('EditionSection_annuler_closesSection', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Page />, { route: '/page' });
    await user.click(modifier('Section un'));
    await user.click(screen.getByRole('button', { name: 'Annuler' }));
    expect(screen.getByText('Lecture Section un : A')).toBeInTheDocument();
    await waitFor(() => expect(document.activeElement).toBe(modifier('Section un')));
  });

  it('EditionSection_linkWhenDirty_guardThenAbandonNavigates', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Page />, { route: '/page' });
    await user.click(modifier('Section un'));
    await user.type(screen.getByLabelText('Champ Section un'), 'Z');
    await user.click(screen.getByRole('link', { name: 'Aller ailleurs' }));

    expect(screen.getByTestId('emplacement')).toHaveTextContent('/page');
    expect(screen.getByRole('alert')).toHaveTextContent('ne sont pas enregistrées');
    await user.click(screen.getByRole('button', { name: 'Abandonner et quitter la page' }));
    await waitFor(() => expect(screen.getByTestId('emplacement')).toHaveTextContent('/ailleurs'));
  });

  it('EditionSection_linkWhenNotDirty_navigatesDirectly', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Page />, { route: '/page' });
    await user.click(modifier('Section un'));
    await user.click(screen.getByRole('link', { name: 'Aller ailleurs' }));
    expect(screen.getByTestId('emplacement')).toHaveTextContent('/ailleurs');
  });

  it('EditionSection_linkWhenDirty_continueStaysOnPage', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Page />, { route: '/page' });
    await user.click(modifier('Section un'));
    await user.type(screen.getByLabelText('Champ Section un'), 'Z');
    await user.click(screen.getByRole('link', { name: 'Aller ailleurs' }));
    await user.click(screen.getByRole('button', { name: 'Continuer la saisie' }));
    expect(screen.getByTestId('emplacement')).toHaveTextContent('/page');
    expect(screen.getByLabelText('Champ Section un')).toHaveValue('AZ');
  });

  it('demanderNavigation_whenDirty_guardThenAbandonNavigates', async () => {
    const user = userEvent.setup();
    renderWithProviders(<Page />, { route: '/page' });
    await user.click(modifier('Section un'));
    await user.type(screen.getByLabelText('Champ Section un'), 'Z');
    await user.click(screen.getByRole('button', { name: 'Action cloche' }));
    expect(screen.getByTestId('emplacement')).toHaveTextContent('/page');
    await user.click(screen.getByRole('button', { name: 'Abandonner et quitter la page' }));
    await waitFor(() => expect(screen.getByTestId('emplacement')).toHaveTextContent('/cloche'));
  });

  // Lot T : changement d'établissement actif pendant une saisie (action faite après l'abandon).
  it('demanderNavigation_avecAvant_memePage_confirmationPuisActionSansNavigation', async () => {
    const avant = vi.fn();
    function BoutonEtab() {
      return <button type="button" onClick={() => { if (demanderNavigation('/page', { avant, libelle: "Abandonner et changer d'établissement" })) avant(); }}>Changer</button>;
    }
    const user = userEvent.setup();
    renderWithProviders(<><BoutonEtab /><Page /></>, { route: '/page' });
    await user.click(modifier('Section un'));
    await user.type(screen.getByLabelText('Champ Section un'), 'Z');
    await user.click(screen.getByRole('button', { name: 'Changer' }));
    expect(avant).not.toHaveBeenCalled();
    await user.click(screen.getByRole('button', { name: "Abandonner et changer d'établissement" }));
    await waitFor(() => expect(avant).toHaveBeenCalledTimes(1));
    expect(screen.getByTestId('emplacement')).toHaveTextContent('/page');
  });

  it('demanderNavigation_avecAvant_continuer_aucuneAction', async () => {
    const avant = vi.fn();
    function BoutonEtab() {
      return <button type="button" onClick={() => { demanderNavigation('/autre', { avant }); }}>Changer</button>;
    }
    const user = userEvent.setup();
    renderWithProviders(<><BoutonEtab /><Page /></>, { route: '/page' });
    await user.click(modifier('Section un'));
    await user.type(screen.getByLabelText('Champ Section un'), 'Z');
    await user.click(screen.getByRole('button', { name: 'Changer' }));
    await user.click(screen.getByRole('button', { name: 'Continuer la saisie' }));
    expect(avant).not.toHaveBeenCalled();
    expect(screen.getByLabelText('Champ Section un')).toHaveValue('AZ');
  });

  it('demanderNavigation_avecAvant_autrePage_actionPuisNavigation', async () => {
    const avant = vi.fn();
    function BoutonEtab() {
      return <button type="button" onClick={() => { demanderNavigation('/autre', { avant }); }}>Changer</button>;
    }
    const user = userEvent.setup();
    renderWithProviders(<><BoutonEtab /><Page /></>, { route: '/page' });
    await user.click(modifier('Section un'));
    await user.type(screen.getByLabelText('Champ Section un'), 'Z');
    await user.click(screen.getByRole('button', { name: 'Changer' }));
    await user.click(screen.getByRole('button', { name: 'Abandonner et quitter la page' }));
    await waitFor(() => expect(screen.getByTestId('emplacement')).toHaveTextContent('/autre'));
    expect(avant).toHaveBeenCalledTimes(1);
  });

  it('demanderNavigation_whenNotDirtyOrNoPage_allows', async () => {
    expect(demanderNavigation('/ailleurs')).toBe(true);
    const user = userEvent.setup();
    renderWithProviders(<Page />, { route: '/page' });
    await user.click(modifier('Section un'));
    await user.click(screen.getByRole('button', { name: 'Action cloche' }));
    expect(screen.getByTestId('emplacement')).toHaveTextContent('/cloche');
  });

  it('EditionSection_whileSaving_noOtherSectionOpensNorAbandon', async () => {
    // Section dont l'enregistrement est asynchrone (comme une commande Tauri lente).
    let finir: () => void = () => {};
    function SectionLente() {
      const { active, terminer } = useEditionSections();
      const enEdition = active === 'lente';
      const [valeur, setValeur] = useState('L');
      const [enCours, setEnCours] = useState(false);
      return (
        <SectionEditable
          id="lente"
          titre="Section lente"
          premierChamp="champ-lente"
          modifie={enEdition && valeur !== 'L'}
          enCours={enCours}
          onEnregistrer={() => {
            setEnCours(true);
            finir = () => { setEnCours(false); terminer('lente'); };
          }}
        >
          {enEdition ? <input id="champ-lente" aria-label="Champ lente" value={valeur} onChange={e => setValeur(e.target.value)} /> : <span>Lecture lente</span>}
        </SectionEditable>
      );
    }
    const user = userEvent.setup();
    renderWithProviders(
      <EditionSectionsProvider>
        <Link to="/ailleurs">Aller ailleurs</Link>
        <Emplacement />
        <SectionLente />
        <SectionTest id="deux" titre="Section deux" initial="B" onSave={vi.fn()} />
      </EditionSectionsProvider>,
      { route: '/page' },
    );
    await user.click(modifier('Section lente'));
    await user.type(screen.getByLabelText('Champ lente'), 'Z');
    await user.click(screen.getByRole('button', { name: 'Enregistrer' }));
    // Pendant l'enregistrement : aucune autre section ne s'ouvre, la saisie envoyée reste affichée.
    expect(modifier('Section deux')).toBeDisabled();
    await user.click(screen.getByRole('link', { name: 'Aller ailleurs' }));
    expect(screen.getByRole('button', { name: 'Abandonner et quitter la page' })).toBeDisabled();
    expect(screen.getByTestId('emplacement')).toHaveTextContent('/page');
    expect(screen.getByLabelText('Champ lente')).toHaveValue('LZ');
    // Fin de l'enregistrement : les autres sections s'ouvrent de nouveau.
    React.act(() => finir());
    await waitFor(() => expect(modifier('Section deux')).not.toBeDisabled());
    await user.click(modifier('Section deux'));
    expect(screen.getByLabelText('Champ Section deux')).toBeInTheDocument();
  });

  it('EditionSection_open_userFocusedAnotherFieldFirst_focusNotStolen', async () => {
    // Clic sur « Modifier » puis, avant le placement du focus, clic dans un autre champ de la section.
    function SectionDeuxChamps() {
      const { active } = useEditionSections();
      const enEdition = active === 'deux-champs';
      const [a, setA] = useState('');
      const [b, setB] = useState('');
      return (
        <SectionEditable id="deux-champs" titre="Deux champs" premierChamp="champ-a" modifie={enEdition && (a !== '' || b !== '')} onEnregistrer={vi.fn()}>
          {enEdition ? (
            <>
              <input id="champ-a" aria-label="Champ A" value={a} onChange={e => setA(e.target.value)} />
              <input id="champ-b" aria-label="Champ B" value={b} onChange={e => setB(e.target.value)} />
            </>
          ) : <span>Lecture</span>}
        </SectionEditable>
      );
    }
    vi.useFakeTimers({ toFake: ['setTimeout'] });
    try {
      renderWithProviders(<EditionSectionsProvider><SectionDeuxChamps /></EditionSectionsProvider>, { route: '/page' });
      React.act(() => { modifier('Deux champs').click(); });
      const champB = screen.getByLabelText('Champ B');
      champB.focus();
      React.act(() => { vi.runAllTimers(); });
      expect(document.activeElement).toBe(champB);
    } finally {
      vi.useRealTimers();
    }
  });

  it('useEditionSections_withoutProvider_throws', () => {
    function Sans() { useEditionSections(); return null; }
    const err = vi.spyOn(console, 'error').mockImplementation(() => {});
    expect(() => renderWithProviders(<Sans />)).toThrow(/EditionSectionsProvider/);
    err.mockRestore();
  });
});
