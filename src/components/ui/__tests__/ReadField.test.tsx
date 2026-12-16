import { describe, it, expect } from 'vitest'
import { render, screen } from '@testing-library/react'
import { ReadField } from '../ReadField'

describe('ReadField', () => {
  it('affiche la valeur, ou un tiret si elle est vide', () => {
    const { rerender } = render(<ReadField label="N°" value="OP-42" />)
    expect(screen.getByText('OP-42')).toBeInTheDocument()
    rerender(<ReadField label="N°" value={null} />)
    expect(screen.getByText('–')).toBeInTheDocument()
  })

  it('autorise le retour à la ligne d\'une valeur très longue (pas de débordement de la carte)', () => {
    render(<ReadField label="N°" value={'A'.repeat(50)} mono />)
    expect(screen.getByText('A'.repeat(50))).toHaveClass('wrap-break-word', 'font-mono')
    expect(screen.getByText('N°').parentElement).toHaveClass('min-w-0')
  })
})
