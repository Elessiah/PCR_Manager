import tailwindcss from 'tailwindcss'
import autoprefixer from 'autoprefixer'
import postcssSafari13 from './postcss-safari13.js'

export default {
  // Ordre : Tailwind génère le CSS, postcss-safari13 sépare les listes de sélecteurs que
  // Safari 13 rejetterait en bloc, autoprefixer ajoute les préfixes (browserslist de package.json).
  plugins: [tailwindcss(), postcssSafari13(), autoprefixer()],
}
