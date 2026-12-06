// Plugin PostCSS : CSS lisible par le WebKit des Mac anciens (Safari 13, macOS Catalina).
//
// Une règle dont UN sélecteur est inconnu du navigateur est ignorée EN ENTIER. Le préambule de
// Tailwind 3.4 groupe par exemple `button, input:where([type=button]), …` : Safari 13 ne connaît
// pas `:where()` (Safari 14) et perdait aussi la règle pour `button` (fond transparent), d'où des
// boutons au fond gris natif. Chaque sélecteur d'une liste contenant `:where(`, `:is(`, `:has(`
// ou `:focus-visible` devient ici sa propre règle, dans le même ordre : même cascade pour les
// navigateurs récents.
const SELECTEURS_RECENTS = /:(where|is|has)\(|:focus-visible\b/;

/** @type {import('postcss').PluginCreator<void>} */
const postcssSafari13 = () => ({
  postcssPlugin: 'postcss-safari13',
  Rule(rule) {
    if (!SELECTEURS_RECENTS.test(rule.selector)) return;
    const selecteurs = rule.selectors;
    if (selecteurs.length < 2) return;
    for (const selecteur of selecteurs) rule.cloneBefore({ selector: selecteur });
    rule.remove();
  },
});
postcssSafari13.postcss = true;

export default postcssSafari13;
