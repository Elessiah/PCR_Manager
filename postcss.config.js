import tailwindcss from 'tailwindcss'
import autoprefixer from 'autoprefixer'

export default {
  // Tailwind génère le CSS, autoprefixer ajoute les préfixes utiles (browserslist de package.json).
  plugins: [tailwindcss(), autoprefixer()],
}
