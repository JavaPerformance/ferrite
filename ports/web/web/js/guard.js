// A classic (non-module) script that runs before the app. Opened from the
// disk (file://), some browsers refuse ES modules or WebAssembly fetched
// from files; the app then never starts. This says what to do instead of
// leaving "Loading…" on the screen. The text is the same as release.js's
// FILE_ADVICE (the Node tests compare them).
(function () {
  'use strict';
  if (location.protocol !== 'file:') return;
  var ADVICE =
    'This browser does not run the game from a file on the disk (it blocks WebAssembly or scripts ' +
    'opened as file://). To play, start a small local web server in the release’s web folder, ' +
    'for example: python3 -m http.server --bind 127.0.0.1 8000 — then open 127.0.0.1:8000 in the browser. ' +
    'Or download the tape and load it in an emulator.';
  var shown = false;
  function advise() {
    if (shown || window.ferrite) return;
    shown = true;
    var sp = document.getElementById('splash');
    var tx = document.getElementById('splash-text');
    if (sp) {
      sp.hidden = false;
      sp.classList.add('error');
    }
    if (tx) tx.textContent = ADVICE;
  }
  window.ferriteFileAdvice = advise;
  // A module script that cannot load fires "error" on its element.
  window.addEventListener(
    'error',
    function (e) {
      var t = e.target;
      if (t && t.tagName === 'SCRIPT') advise();
    },
    true
  );
  // Nothing at all (a browser that drops it silently): after a while.
  setTimeout(advise, 12000);
})();
