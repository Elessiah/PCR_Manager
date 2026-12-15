// Écran de démarrage : progression réelle étape par étape.
//
// Script classique (pas un module) chargé avant le bundle : il fonctionne même si le bundle de
// l'application ne se charge pas, et respecte la CSP Tauri (`script-src 'self'`, pas de script
// inline). L'application signale ses étapes via `window.PCRSplash` (voir src/lib/splash.ts).
//
// Pour distinguer « lent » de « bloqué » :
//  - un compteur de secondes avancé par JavaScript : s'il avance, l'application fonctionne ;
//  - la durée de l'étape en cours, et un avertissement quand elle dépasse SLOW_MS ;
//  - toute erreur JavaScript ou tout fichier qui ne se charge pas est affiché à l'écran,
//    au lieu de laisser un écran de chargement muet.
// Rien n'est journalisé ni envoyé : l'erreur n'est affichée que dans la fenêtre.
(function () {
  'use strict';

  var SLOW_MS = 10000;
  // Version minimale de WebView2 : cible de compilation du bundle (build-target.ts, chrome130).
  // L'installeur n'embarque WebView2 que si aucune n'est installée : une WebView2 plus ancienne
  // (poste jamais mis à jour) reste en place, et le bundle échouerait sans raison claire.
  var MIN_CHROMIUM = 130;
  var MAX_ERROR_LENGTH = 300;
  var STEPS = [
    { id: 'html', label: 'Ouverture de la fenêtre' },
    { id: 'script', label: "Chargement de l'interface" },
    {
      id: 'db',
      label: 'Ouverture de la base de données chiffrée',
      hint:
        "macOS demande peut-être l'accès au trousseau : la fenêtre de mot de passe peut être " +
        'cachée derrière PCR Manager (Cmd+Tab ou Mission Control). Saisissez le mot de passe ' +
        'de la session puis cliquez « Toujours autoriser ».',
    },
    { id: 'session', label: 'Vérification de la session' },
  ];

  var root = document.getElementById('splash');
  if (!root) return;

  var listEl = root.querySelector('[data-splash-steps]');
  var barEl = root.querySelector('[data-splash-bar]');
  var elapsedEl = root.querySelector('[data-splash-elapsed]');
  var statusEl = root.querySelector('[data-splash-status]');
  var slowEl = root.querySelector('[data-splash-slow]');
  var errorEl = root.querySelector('[data-splash-error]');
  var engineEl = root.querySelector('[data-splash-engine]');
  var errorTextEl = root.querySelector('[data-splash-error-text]');
  var reloadEl = root.querySelector('[data-splash-reload]');
  var subtitleEl = root.querySelector('[data-splash-subtitle]');

  var startedAt = Date.now();
  var current = 0;
  var stepStartedAt = startedAt;
  var durations = [];
  var finished = false;
  var failed = false;
  var timer = null;

  var items = STEPS.map(function (step) {
    var li = document.createElement('li');
    li.className = 'splash-step';
    var icon = document.createElement('span');
    icon.className = 'splash-step-icon';
    icon.setAttribute('aria-hidden', 'true');
    var label = document.createElement('span');
    label.className = 'splash-step-label';
    label.textContent = step.label;
    var time = document.createElement('span');
    time.className = 'splash-step-time';
    li.appendChild(icon);
    li.appendChild(label);
    li.appendChild(time);
    if (listEl) listEl.appendChild(li);
    return { li: li, icon: icon, time: time };
  });

  function seconds(ms) {
    return Math.floor(ms / 1000) + ' s';
  }

  function render() {
    var now = Date.now();
    for (var i = 0; i < items.length; i++) {
      var state = i < current ? 'done' : i === current ? (failed ? 'error' : 'active') : 'pending';
      items[i].li.setAttribute('data-state', state);
      items[i].icon.textContent = state === 'done' ? '✓' : state === 'error' ? '✕' : '';
      if (state === 'done') items[i].time.textContent = durations[i] >= 1000 ? seconds(durations[i]) : '';
      else if (state === 'active' || state === 'error') items[i].time.textContent = seconds(now - stepStartedAt);
      else items[i].time.textContent = '';
    }
    if (barEl) {
      var pct = Math.min(100, ((current + (failed ? 0 : 0.5)) / STEPS.length) * 100);
      barEl.style.width = pct + '%';
    }
    if (elapsedEl) elapsedEl.textContent = 'Temps écoulé : ' + seconds(now - startedAt);
    if (statusEl && current < STEPS.length) {
      var text = 'Étape ' + (current + 1) + ' sur ' + STEPS.length + ' : ' + STEPS[current].label;
      if (statusEl.textContent !== text) statusEl.textContent = text;
    }
    if (slowEl) {
      var slow = !failed && current < STEPS.length && now - stepStartedAt >= SLOW_MS;
      slowEl.hidden = !slow;
      if (slow) {
        var hint = STEPS[current].hint;
        slowEl.textContent =
          "Cette étape prend plus de temps que d'habitude. Tant que le compteur avance, " +
          "l'application fonctionne : patientez." + (hint ? ' ' + hint : '');
      }
    }
  }

  function goTo(id) {
    if (finished || failed) return;
    var index = -1;
    for (var i = 0; i < STEPS.length; i++) if (STEPS[i].id === id) index = i;
    if (index <= current) return; // étape inconnue ou déjà passée : on ne recule jamais
    var now = Date.now();
    durations[current] = now - stepStartedAt;
    for (var j = current + 1; j < index; j++) durations[j] = 0;
    current = index;
    stepStartedAt = now;
    render();
  }

  function stop() {
    if (timer !== null) clearInterval(timer);
    timer = null;
  }

  function finish() {
    if (finished || failed) return;
    finished = true;
    stop();
    root.classList.add('fading');
    setTimeout(function () {
      if (root.parentNode) root.parentNode.removeChild(root);
    }, 300);
  }

  // Version du moteur d'affichage (WebView2 = « Edg/x.y.z.w » dans l'agent utilisateur), pour
  // savoir si un échec de chargement vient d'une WebView2 trop ancienne (cible : Chrome 130).
  function engineVersion() {
    var ua = (typeof navigator !== 'undefined' && navigator.userAgent) || '';
    var edge = /\bEdg\/([\d.]+)/.exec(ua);
    if (edge) return 'WebView2 ' + edge[1];
    var chrome = /\bChrome\/([\d.]+)/.exec(ua);
    if (chrome) return 'Chromium ' + chrome[1];
    return 'inconnu';
  }

  // Version majeure de Chromium (WebView2 aussi : « Chrome/x » dans l'agent utilisateur), ou null.
  function chromiumMajor() {
    var ua = (typeof navigator !== 'undefined' && navigator.userAgent) || '';
    var chrome = /\bChrome\/(\d+)\./.exec(ua);
    return chrome ? parseInt(chrome[1], 10) : null;
  }

  function fail(message) {
    if (finished || failed) return;
    failed = true;
    stop();
    var text = String(message || 'Erreur inconnue.');
    if (text.length > MAX_ERROR_LENGTH) text = text.slice(0, MAX_ERROR_LENGTH) + '…';
    if (errorTextEl) errorTextEl.textContent = text;
    // Ligne à part, après les détails de diagnostic (ajoutés plus tard, de façon asynchrone) :
    // elle ne s'intercale pas entre l'erreur et sa cause.
    if (engineEl) engineEl.textContent = "Moteur d'affichage : " + engineVersion();
    if (errorEl) errorEl.hidden = false;
    if (subtitleEl) subtitleEl.textContent = 'Démarrage interrompu';
    render();
  }

  function fileName(url) {
    var clean = String(url).split('?')[0].split('#')[0];
    return clean.slice(clean.lastIndexOf('/') + 1) || clean;
  }

  function errorMessage(err) {
    if (!err) return 'erreur inconnue';
    if (err.message) return (err.name ? err.name + ': ' : '') + err.message;
    return String(err);
  }

  // Ajoute une ligne de diagnostic sous l'erreur affichée (jamais journalisée ni envoyée).
  function addDetail(text) {
    if (!errorTextEl) return;
    var line = String(text);
    if (line.length > MAX_ERROR_LENGTH) line = line.slice(0, MAX_ERROR_LENGTH) + '…';
    errorTextEl.textContent += '\n' + line;
  }

  // Blocages par la CSP : l'évènement « error » d'un script n'en donne pas la raison.
  var cspViolations = [];
  document.addEventListener(
    'securitypolicyviolation',
    function (event) {
      cspViolations.push(event.violatedDirective + ' → ' + fileName(event.blockedURI || ''));
    },
    true,
  );

  // Un script de l'application ne s'est pas chargé : on cherche pourquoi, pour que l'erreur
  // affichée dise si le fichier est introuvable, bloqué par la CSP, mal typé ou invalide.
  function diagnoseScript(url, isModule) {
    if (cspViolations.length) addDetail('Bloqué par la CSP : ' + cspViolations.join(', '));
    if (typeof fetch !== 'function') return;
    fetch(url).then(
      function (res) {
        addDetail(
          'Fichier : HTTP ' + res.status + ', type ' + (res.headers.get('content-type') || 'non précisé'),
        );
        if (!res.ok || !isModule) return;
        // Nouvel essai en module : l'échec donne le message exact (ex. syntaxe non reconnue
        // par une WebView2 trop ancienne).
        return import(url).then(
          function () {
            addDetail('Nouvel essai : fichier chargé. Cliquez sur « Recharger ».');
          },
          function (err) {
            addDetail('Erreur : ' + errorMessage(err));
          },
        );
      },
      function (err) {
        addDetail('Lecture du fichier impossible : ' + errorMessage(err));
      },
    );
  }

  // Phase de capture : attrape aussi les fichiers (script, style) qui ne se chargent pas.
  window.addEventListener(
    'error',
    function (event) {
      var target = event.target;
      if (target && target !== window && target.nodeType === 1) {
        var url = target.src || target.href || '';
        // Seuls les fichiers de l'application sont indispensables : une ressource externe
        // (aucune n'est prévue : application hors ligne) ne doit pas faire croire à une panne.
        if (url && url.indexOf(window.location.origin + '/') === 0) {
          var alreadyFailed = failed;
          fail("Impossible de charger un fichier de l'application (" + fileName(url) + ').');
          if (!alreadyFailed && target.tagName === 'SCRIPT') diagnoseScript(url, target.type === 'module');
        }
        return;
      }
      fail(event.message || (event.error && event.error.message));
    },
    true,
  );
  window.addEventListener('unhandledrejection', function (event) {
    var reason = event.reason;
    fail((reason && reason.message) || reason);
  });

  if (reloadEl) {
    reloadEl.addEventListener('click', function () {
      window.location.reload();
    });
  }

  window.PCRSplash = { step: goTo, finish: finish, fail: fail };

  goTo('script');
  timer = setInterval(render, 500);
  render();

  var major = chromiumMajor();
  if (major !== null && major < MIN_CHROMIUM) {
    fail(
      'WebView2 trop ancienne : PCR Manager demande la version ' + MIN_CHROMIUM + ' ou plus récente. ' +
        'Mettez Windows à jour (Windows Update), puis relancez PCR Manager.',
    );
  }
})();
