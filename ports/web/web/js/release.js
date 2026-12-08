// A release's playable page (Ferrite's Release button, U4.1 D15): the
// studio copies this app into a release's `web/play/` folder and puts a
//
//   <meta name="ferrite-release" content='{"title":…,"tape":…,"model":…}'>
//
// into its index.html. The app then plays that one game: a "Play" button
// over the picture (browsers start sound only after a click or a key), the
// model set, the tape loaded from the release's own folder (same origin:
// the CSP's connect-src 'self' stays). No service worker, no resumed
// session, no demo game. Plain data and DOM-free parsing: the Node tests
// import it too.

/**
 * The release config of a page, or null for the ordinary app.
 * `content`: the meta element's content attribute (JSON).
 */
export function parseRelease(content) {
  if (!content) return null;
  let v;
  try {
    v = JSON.parse(content);
  } catch {
    return null;
  }
  if (!v || typeof v.tape !== 'string' || !v.tape) return null;
  // The tape must come from this folder or the release's (no other site).
  if (/^[a-z][a-z0-9+.-]*:/i.test(v.tape) || v.tape.startsWith('//')) return null;
  const name = v.tape.split('/').pop().split('?')[0] || 'game.tap';
  return Object.freeze({
    title: typeof v.title === 'string' && v.title ? v.title : name,
    tape: v.tape,
    name: decodeURIComponent(name),
    model: typeof v.model === 'string' && v.model ? v.model : '48k',
    entry: Number.isInteger(v.entry) ? v.entry : null,
  });
}

/** The release config of `doc` (null: the ordinary app). */
export function releaseOf(doc) {
  const m = doc.querySelector('meta[name="ferrite-release"]');
  return parseRelease(m && m.getAttribute('content'));
}

/** What the page says when the browser will not run it from a file. */
export const FILE_ADVICE =
  'This browser does not run the game from a file on the disk (it blocks WebAssembly or scripts ' +
  'opened as file://). To play, start a small local web server in the release’s web folder, ' +
  'for example: python3 -m http.server --bind 127.0.0.1 8000 — then open 127.0.0.1:8000 in the browser. ' +
  'Or download the tape and load it in an emulator.';
