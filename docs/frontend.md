# Frontend React

## Bootstrap

React 19 est initialisé dans `src/main.tsx` avec `ReactDOM.createRoot()`. Le rendu s'effectue dans l'élément `#root` du DOM.

TanStack Query v5 est configuré dans `main.tsx` via un `QueryClient` sans options explicites de retry, gcTime ou staleTime (utilise les défauts). Le client est fourni à l'application via `QueryClientProvider`.

L'application utilise `BrowserRouter` de React Router 8 (mode déclaratif, imports depuis `react-router`). `App.tsx` constitue la racine des routes.

```tsx
<QueryClientProvider client={queryClient}>
  <BrowserRouter>
    <App />
  </BrowserRouter>
</QueryClientProvider>
```

## Moteur d'affichage : WebView2

Sous Windows 11, Tauri affiche l'interface dans **WebView2** (Chromium Edge, mis à jour par Windows). Lot W4 (décision utilisateur du 15/12/2026) :

- cible de compilation `['es2024', 'chrome130']` (`build-target.ts`, utilisée par `vite.config.ts`), gardée par `src/test/build-target.test.ts` : cible exacte, syntaxe plus récente transformée, aucune API plus récente que Chrome 130 dans le bundle produit (Oxc, le transformateur de Vite 8, abaisse la syntaxe, pas les API) ;
- les anciens contournements de Safari 13 (repli `gap` flex, plugin PostCSS, garde `safari13-compat`) sont retirés ; plus de PostCSS ni d'autoprefixer depuis Tailwind 4 (lot W4b) ;
- CSP stricte et ressources embarquées, gardées par `src/test/offline-assets.test.ts` ;
- l'installeur embarque WebView2 (`webviewInstallMode: offlineInstaller`), sans téléchargement à l'installation ; il ne l'installe que si aucune WebView2 n'est présente : une WebView2 déjà installée mais plus ancienne que Chrome 130 (poste jamais mis à jour) reste en place. Pas de `minimumWebview2Version` (sa mise à jour passe par EdgeUpdate, donc par le réseau) : l'écran de démarrage refuse de continuer et demande de mettre Windows à jour ;
- en cas d'échec de chargement, l'écran de démarrage (`public/splash.js`) affiche la raison exacte et la version de WebView2.

## Routage

| Chemin | Composant | Module |
|--------|-----------|--------|
| `/` | `Dashboard` | dashboard |
| `/etablissement` | `Etablissement` | etablissement |
| `/travailleurs` | `TravailleursList` | travailleurs |
| `/travailleurs/:id` | `TravailleurFiche` | travailleurs |
| `/appareils` | `AppareilsList` | appareils |
| `/appareils/:id` | `AppareilFiche` | appareils |
| `/actions` | `Actions` | actions |
| `/historique` | `HistoriquePage` (`?ouvrir=<id>` : section de cet appareil ouverte) | historique |

Toutes les routes sont imbriquées dans `<AppShell />` qui fournit le layout principal.

## Données : TanStack Query

Les données métier sont récupérées via `useQuery` depuis `src/lib/api.ts` :

- `['travailleurs']` → `api.travailleur.list()`
- `['appareils']` → `api.appareil.list()`
- `['verifications']` → `api.verification.list()`
- `['controles']` → `api.controleQualite.list()`

Les mutations utilisent `useMutation` avec invalidation implicite du cache via les commandes backend. Pas de configuration explicite d'`invalidateQueries` en frontend actuellement.

## Wrapper IPC — src/lib/api.ts

L'objet `api` expose des sous-objets par domaine métier. Chaque méthode invoque `invoke()` de `@tauri-apps/api/core`.

Exemples de signatures :

- `api.travailleur.list()` → `Promise<Travailleur[]>`
- `api.appareil.create(input)` → `Promise<number>` (retourne l'ID créé)
- `api.formation.set({ travailleurIds, appareilId, dateFormation })` → `Promise<void>`

Domaines : `etablissement`, `travailleur`, `habilitation`, `formation`, `evaluation`, `appareil`, `verification`, `controleQualite`, `panne`, `preventive`, `vtInterne`, `historique`, `document`, `data`, `connexion`, `parametres`, `reinitialisation`, `startup`, `totpAuth`, `travailleurAppareil`.

## Design System

### Tailwind + OKLCH

Tailwind CSS 4 (lot W4b) passe par le plugin Vite `@tailwindcss/vite` ; sa configuration est en CSS, dans le bloc `@theme` de `src/index.css` (plus de `tailwind.config.ts` ni de PostCSS ; `vite.config.ts` fixe `css.postcss` à vide pour ne pas lire un `postcss.config.js` d'un dossier parent). Les couleurs du thème renvoient aux variables CSS OKLCH définies dans le même fichier :

- Neutres : `--bg`, `--surface`, `--surface-2`, `--surface-hover`, `--border`, `--border-strong`, `--text`, `--text-muted`, `--text-soft`
- Accent (bleu) : `--accent`, `--accent-hover`, `--accent-soft`, `--accent-soft-border`
- Statuts : `--ok`, `--ok-bg`, `--ok-border` ; `--warn`, `--warn-bg`, `--warn-border` ; `--danger`, `--danger-bg`, `--danger-border` ; `--neutral`, `--neutral-bg`, `--neutral-border`
- Rayon : `--radius: 6px`, `--radius-sm: 4px`

Rendu identique à Tailwind 3 (vérifié en comparant les styles calculés de chaque élément des écrans principaux, données de démonstration, 1024 et 1440 px) grâce à des compatibilités dans `src/index.css` : bordure par défaut grise, texte indicatif gris, curseur main sur les boutons, marge d'origine des cellules de tableau, hauteurs de ligne absolues de `text-xs` à `text-3xl`, couleurs `green-*` / `orange-*` utilisées aux valeurs de Tailwind 3. L'espacement vertical entre enfants s'écrit **`espace-y-N`** (utilitaire du projet) et non `space-y-N` : il reprend la règle de Tailwind 3 (marge haute sur chaque enfant visible sauf le premier, marges propres des enfants neutralisées), alors que le `space-y-*` de Tailwind 4 met une marge basse sur tous les enfants sauf le dernier, ce qui décalait les fiches et rognait le bas des fonds de fenêtre `fixed inset-0`. De même, les séparateurs de liste s'écrivent **`divise-y`** (le `divide-y divide-border` de Tailwind 3). Les classes ne sont cherchées que dans `index.html` et `src/` (`@import 'tailwindcss' source(none)` puis `@source`), comme le `content` de Tailwind 3 : sinon Tailwind 4 parcourt tout le dépôt, worktrees compris. Seul changement visible voulu : les opacités sur les couleurs du thème (`hover:bg-danger/90`, `hover:bg-accent/90`, `focus:ring-accent/50`, `focus:ring-danger/50`, `placeholder:text-textSoft/50`), ignorées par Tailwind 3 (couleurs en `var()`), s'appliquent désormais comme écrites (un bouton de suppression reste rouge au survol au lieu de passer au bleu). Garde : `src/test/tailwind4-compat.test.ts`.

Polices : Public Sans (sans-serif, graisses 400/500/600/700), JetBrains Mono (monospace, 400/500), **embarquées** dans l'application : `src/fonts.css` (importé dans `main.tsx`) déclare les `@font-face` sur les fichiers woff2 des paquets `@fontsource/public-sans` et `@fontsource/jetbrains-mono` (licence SIL OFL 1.1, texte dans `public/licences/`, livré avec l'application ; sous-ensembles latin, latin-ext et vietnamese ; `font-display: swap`), copiés par Vite dans `dist/assets` (jamais intégrés en `data:` : `build.assetsInlineLimit` de `vite.config.ts`). Aucun appel à Google Fonts ni à aucun autre service en ligne (règle hors-ligne) : la CSP de `src-tauri/tauri.conf.json` limite `style-src` et `font-src` à `'self'` (+ `'unsafe-inline'` pour les styles), et `src/test/offline-assets.test.ts` vérifie qu'aucune origine distante ne revient dans la CSP, `index.html` ou les feuilles `src/**/*.css`.

### Helper cn()

`src/lib/cn.ts` fournit une fonction pour fusionner des class strings conditionnels :

```ts
export function cn(...args: (string | false | null | undefined)[]): string {
  return args.filter(Boolean).join(' ');
}
```

Utilisée par tous les composants pour composer les classes Tailwind dynamiquement.

## Primitives UI — src/components/ui/

| Composant | Props clés | Usage |
|-----------|-----------|-------|
| `Button` | `variant` ('default', 'primary', 'ghost', 'dangerGhost'), `size` ('default', 'sm', 'icon') | Boutons d'action |
| `Card` / `CardHead` / `CardBody` / `CardTitle` | `className`, `children` | Cartes de contenu |
| `Badge` | `variant` ('ok', 'warn', 'danger', 'neutral', 'accent'), `icon` | Badges de statut |
| `Dot` | — | Indicateur de couleur |
| `Table` / `THead` / `TBody` / `TR` / `TH` / `TD` | `className` | Tableaux de données |
| `Field` / `Label` / `Input` / `Select` / `Textarea` | Attributs HTML standards | Formulaires |
| `KpiTile` | `label`, `value`, `footer` | Tuiles de KPI |
| `Tabs` / `TabList` / `Tab` / `TabPanel` | — | Onglets |
| `PillFilter` | — | Filtres en pilules |
| `DateInput` | `value` (ISO), `onChange`, `min`, `max` | **Seule** saisie de date de l'app : tapée en JJ/MM/AAAA, émise en ISO |

Tous les composants utilisent `React.forwardRef` et acceptent `className` pour surcharge.

### Dates (src/lib/dates.ts)

Toute date est **affichée et saisie en JJ/MM/AAAA**, **enregistrée en ISO `AAAA-MM-JJ`** (fichiers d'import/export inchangés, ISO). Pas de `<input type="date">` visible (ordre jour/mois dépendant de la langue du système) ni de `toLocaleDateString`.

- Saisie : `<DateInput>` + `validateDate(value, rules)` (messages en français). Les « / » s'insèrent pendant la frappe ; l'ISO n'est émis qu'une fois l'année complète.
- Affichage : `formatDateFr(iso, fallback)` / `isoToFr(iso)`. Aucun calcul de fuseau : la date écrite est affichée telle quelle.
- Valeurs héritées (anciennes versions, fichiers importés : « 2016/11/02 », « 1976-04-12 00:00:00 », « 02/11/2016 ») : `normalizeDateValue` les ramène en ISO (avec une heure, même suivie d'un fuseau, la date écrite est gardée, comme `date_enregistree_iso` en Rust pour la migration 6 et l'import) ; l'affichage les montre en JJ/MM/AAAA et `<DateInput>` les remonte en ISO pour que l'enregistrement les accepte.

## Layout

### AppShell

Structure : grid 2 colonnes (240px sidebar + 1fr main).

```tsx
<div className="grid grid-cols-[240px_1fr] h-screen">
  <Sidebar />
  <main className="overflow-auto flex flex-col">
    <Topbar />
    <div className="px-8 pt-7 pb-14 max-w-[1320px] mx-auto w-full">
      <Outlet />
    </div>
  </main>
</div>
```

### Sidebar

Navigation : Dashboard, Établissement, Travailleurs, Appareils, Évaluations, Actions, Historique (lot R). Chaque item possède une icône lucide-react. Le statut actif est marqué par `isActive` de `NavLink`.

Pied de page : avatar + label "PCR Manager" / "Admin".

### Topbar

Breadcrumb de navigation + barre de recherche + avatar utilisateur. Sticky.

## Modules Métier

| Dossier | Pages |
|---------|-------|
| `actions` | `Actions.tsx` |
| `appareils` | `AppareilsList.tsx` (badge « AR »), `AppareilFiche.tsx` (onglets Informations / Contrôles / Maintenances / Historique, `?onglet=` ; les cartes ne montrent que les dernières entrées, lien « Voir tout l'historique » `LienHistorique.tsx`), `StatutEcheance.tsx` (« À venir » : élément pas encore fait, échéance hors de la fenêtre d'alerte ; affichage seulement), `CqEtatBadge.tsx`, `CqDetacheSuppression.tsx`, `VerificationsTechniques.tsx`, `ControleQualiteCard.tsx`, `MaintenancesOnglet.tsx`, `MaintenanceModals.tsx`, `VtGrilleModal.tsx`, `ArFaitModal.tsx`, `RapportPdf.tsx`, `useVtInternePdf.ts` ; échéances communes dans `lib/appareilEcheances.ts` (tableau de bord, Actions, barre latérale, cloche, liste, fiche) |
| `dashboard` | `Dashboard.tsx`, `AlertesCard.tsx` |
| `historique` | `HistoriquePage.tsx` (page « Historique », lecture seule, une section repliable par appareil), `HistoriqueControles.tsx` (aussi l'onglet « Historique » de la fiche, lignes modifiables ; chaque entrée de la page mène à cet onglet ; 50 lignes par appareil puis « Afficher les suivantes », pour rester rapide sur des années ; rapports en lecture seule via `RapportPdf lectureSeule`, index des rapports dans `rapportDe`) ; logique dans `lib/historique.ts` (entrées, tri, filtres, comptes), PDF dans `lib/pdf/historiquePdf.ts` (sans texte libre ni donnée de travailleur) |
| `etablissement` | `Etablissement.tsx`, `EcheancesSections.tsx`, `DocumentPdfRow.tsx`, `LogoSection.tsx`, `DelaisAppareilsSection.tsx` (rappels des appareils) |
| `evaluations` | `EvaluationsPage.tsx` (entrée « Évaluations » du menu), `EvaluationForm.tsx`, `EvaluationHistorique.tsx`, `useEvaluationPdf.ts` |
| `travailleurs` | `TravailleursList.tsx`, `TravailleurFiche.tsx`, `DonneesPersonnellesTab.tsx`, `HabilitationTab.tsx` |
| `formations` | `FormationAppareilLigne.tsx` (carte « Appareils et formation » de l'onglet Habilitation), `TravailleursAffectes.tsx` (fiche appareil, saisie groupée), `SaisieDateFormation.tsx`, `formationQueries.ts` |

## Types Partagés

`src/types/domain.ts` exporte les interfaces métier :

- `Etablissement` : id, denomination, statut_juridique, siret, …, created_at, updated_at
- `Travailleur` : id, etablissement_id, nom, prenom, sexe, date_naissance, …, created_at, updated_at
- `HabilitationStatus` : statut ('validee', 'partielle', 'non_validee'), details (formation_rp_ok, dosimetries_ok, …)
- `Appareil`, `VerificationTechnique`, `ControleQualite`, `Document` définissent le domaine technique

## Liens

- [backend.md](./backend.md) — Commandes Tauri et logique serveur
- [business-logic.md](./business-logic.md) — Règles métier (habilitation, validations)
