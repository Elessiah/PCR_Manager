// Lot M (revue sécurité cycle 1) : fermeture d'une fenêtre par son fond sans perte de saisie.
import { describe, it, expect, vi } from 'vitest';
import { render, screen, fireEvent } from '@testing-library/react';
import { useClicFond } from '../useClicFond';

function Fenetre({ onClose, bloque }: { onClose: () => void; bloque?: boolean }) {
  const fond = useClicFond(onClose, bloque);
  return (
    <div ref={fond.fondRef} data-testid="fond" onMouseDown={fond.onMouseDown} onClick={fond.onClick}>
      <div ref={fond.cadreRef} data-testid="cadre">
        <div role="dialog" onClick={e => e.stopPropagation()}>
          <input aria-label="Champ" />
        </div>
      </div>
    </div>
  );
}

function rendre(bloque?: boolean) {
  const onClose = vi.fn();
  render(<Fenetre onClose={onClose} bloque={bloque} />);
  return { onClose, fond: screen.getByTestId('fond'), cadre: screen.getByTestId('cadre') };
}

describe('useClicFond', () => {
  it('clic commencé et terminé sur le fond ou le cadre : ferme', () => {
    const { onClose, fond, cadre } = rendre();
    fireEvent.mouseDown(fond);
    fireEvent.click(fond);
    expect(onClose).toHaveBeenCalledTimes(1);
    fireEvent.mouseDown(cadre);
    fireEvent.click(cadre);
    expect(onClose).toHaveBeenCalledTimes(2);
  });

  it('sélection commencée dans un champ, relâchée sur le fond : ne ferme pas', () => {
    const { onClose, fond } = rendre();
    fireEvent.mouseDown(screen.getByLabelText('Champ'));
    fireEvent.click(fond);
    expect(onClose).not.toHaveBeenCalled();
  });

  it('pression sur le fond, relâchée dans la fenêtre : ne ferme pas, et la pression ne reste pas mémorisée', () => {
    const { onClose, fond } = rendre();
    fireEvent.mouseDown(fond);
    fireEvent.click(screen.getByLabelText('Champ'));
    expect(onClose).not.toHaveBeenCalled();
    // Un clic ultérieur parti d'un champ et relâché sur le fond ne profite pas de l'ancienne pression.
    fireEvent.mouseDown(screen.getByLabelText('Champ'));
    fireEvent.click(fond);
    expect(onClose).not.toHaveBeenCalled();
  });

  it('click sans mousedown préalable (clic synthétique) : ne ferme pas', () => {
    const { onClose, fond } = rendre();
    fireEvent.click(fond);
    expect(onClose).not.toHaveBeenCalled();
  });

  it('pression sur la barre de défilement du fond : ne ferme pas', () => {
    const { onClose, fond } = rendre();
    Object.defineProperty(fond, 'offsetWidth', { configurable: true, value: 1000 });
    Object.defineProperty(fond, 'clientWidth', { configurable: true, value: 985 });
    fireEvent.mouseDown(fond, { clientX: 995 });
    fireEvent.click(fond, { clientX: 995 });
    expect(onClose).not.toHaveBeenCalled();
    fireEvent.mouseDown(fond, { clientX: 20 });
    fireEvent.click(fond, { clientX: 20 });
    expect(onClose).toHaveBeenCalledTimes(1);
  });

  it('saisie en cours (bloque) : ne ferme jamais', () => {
    const { onClose, fond } = rendre(true);
    fireEvent.mouseDown(fond);
    fireEvent.click(fond);
    expect(onClose).not.toHaveBeenCalled();
  });
});
