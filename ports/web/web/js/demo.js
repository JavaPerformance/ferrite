// The built-in demo game: a tape bundled with the app. build.sh copies it
// from games/showcase/ into dist/games/, so it is served from the app's own
// origin and the service worker precaches it with the rest of the build
// (it plays offline). The app opens it like a file the user opened, on the
// model given here. Plain data: the Node tests import it too.

export const DEMO = Object.freeze({
  title: 'Glimmerwood',
  /** Relative to the page (same origin: the CSP allows nothing else). */
  url: 'games/glimmerwood.tzx',
  /** The name it is opened under (its extension picks the loader). */
  name: 'glimmerwood.tzx',
  /** The 128K for the AY music (the game also runs on the 48K). */
  model: '128k',
  blurb: "an original game made with Ferrite's Game Kit",
  description: "Glimmerwood: an original game made with Ferrite's Game Kit — 48K/128K, AY music on the 128K.",
});
