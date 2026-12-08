// Smoke test of the extension without VS Code: extension.js is loaded
// against a stand-in `vscode` module (the parts it uses), started on a
// copy of the Game Kit's demos with the real zx-lang-server, and its
// providers are called as the editor would call them.
//
//   node editors/vscode/test/smoke.js [path/to/zx-lang-server]
//
// Nothing of VS Code's is touched; the copy is removed at the end.
'use strict';

const assert = require('assert');
const fs = require('fs');
const os = require('os');
const path = require('path');
const Module = require('module');

const here = __dirname;
const server = path.resolve(process.argv[2] || path.join(here, '../../../target/release/zx-lang-server'));
const scratch = fs.mkdtempSync(path.join(os.tmpdir(), 'ferrite-vscode-smoke-'));
fs.cpSync(path.join(here, '../../../games/kit'), path.join(scratch, 'kit'), { recursive: true, filter: (p) => path.basename(p) !== 'build' });
// Generated headers (go to definition) are written in the scratch folder too.
process.env.ZX_LANG_SERVER_CACHE = path.join(scratch, 'cache');

// ------------------------------------------------------------ a stand-in vscode

class Position { constructor(line, character) { this.line = line; this.character = character; } }
class Range { constructor(start, end) { this.start = start; this.end = end; } }
class Location { constructor(uri, range) { this.uri = uri; this.range = range; } }
class Uri {
  constructor(s) {
    this.s = s;
    this.scheme = s.slice(0, s.indexOf(':'));
    this.fsPath = s.startsWith('file://') ? decodeURIComponent(s.slice(7)) : s;
  }
  toString() { return this.s; }
  static parse(s) { return new Uri(s); }
  static file(p) { return new Uri('file://' + encodeURI(p)); }
}
class Hover { constructor(contents, range) { this.contents = contents; this.range = range; } }
class MarkdownString { constructor(value) { this.value = value; } }
class CompletionItem { constructor(label, kind) { this.label = label; this.kind = kind; } }
class CompletionList { constructor(items, isIncomplete) { this.items = items; this.isIncomplete = isIncomplete; } }
class SignatureHelp {}
class SignatureInformation { constructor(label, documentation) { this.label = label; this.documentation = documentation; this.parameters = []; } }
class ParameterInformation { constructor(label) { this.label = label; } }
class DocumentSymbol { constructor(name, detail, kind, range, selectionRange) { Object.assign(this, { name, detail, kind, range, selectionRange, children: [] }); } }
class SymbolInformation { constructor(name, kind, containerName, location) { Object.assign(this, { name, kind, containerName, location }); } }
class WorkspaceEdit {
  constructor() { this.edits = []; }
  replace(uri, range, newText) { this.edits.push({ uri: uri.toString(), range, newText }); }
}
class CodeAction { constructor(title, kind) { this.title = title; this.kind = kind; } }
class InlayHint { constructor(position, label) { this.position = position; this.label = label; } }
class Diagnostic { constructor(range, message, severity) { Object.assign(this, { range, message, severity }); } }
class DebugAdapterExecutable { constructor(command, args) { this.command = command; this.args = args; } }
class EventEmitter {
  constructor() { this.ls = []; this.event = (f) => { this.ls.push(f); return { dispose() {} }; }; }
  fire(x) { this.ls.forEach((f) => f(x)); }
}

const providers = {};
const listeners = { open: [], close: [], change: [], save: [], config: [] };
const factories = {};
const commands = {};
const warnings = [];
let log = '';
const diagnostics = new Map();
const settings = { 'server.path': server };
const listen = (k) => (f) => { listeners[k].push(f); return { dispose() {} }; };
const provide = (k) => (sel, p, ...rest) => { providers[k] = { sel, p, rest }; return { dispose() {} }; };

const vscode = {
  Position, Range, Location, Uri, Hover, MarkdownString, CompletionItem, CompletionList, SignatureHelp,
  SignatureInformation, ParameterInformation, DocumentSymbol, SymbolInformation, WorkspaceEdit, CodeAction,
  InlayHint, Diagnostic, DebugAdapterExecutable, EventEmitter,
  CodeActionKind: { QuickFix: 'quickfix' },
  DiagnosticSeverity: { Error: 0, Warning: 1 },
  workspace: {
    textDocuments: [],
    workspaceFolders: [{ uri: Uri.file(path.join(scratch, 'kit')), name: 'kit' }],
    getConfiguration: () => ({ get: (k, d) => (k in settings ? settings[k] : d) }),
    onDidOpenTextDocument: listen('open'),
    onDidCloseTextDocument: listen('close'),
    onDidChangeTextDocument: listen('change'),
    onDidSaveTextDocument: listen('save'),
    onDidChangeConfiguration: listen('config'),
  },
  window: {
    createOutputChannel: () => ({ append(s) { log += s; }, appendLine(s) { log += s + '\n'; }, dispose() {} }),
    showWarningMessage: (m) => warnings.push(m),
  },
  languages: {
    createDiagnosticCollection: () => ({
      set: (uri, ds) => diagnostics.set(uri.toString(), ds),
      get: (uri) => diagnostics.get(uri.toString()),
      delete: (uri) => diagnostics.delete(uri.toString()),
      clear: () => diagnostics.clear(),
      dispose() {},
    }),
    registerHoverProvider: provide('hover'),
    registerCompletionItemProvider: provide('completion'),
    registerSignatureHelpProvider: provide('signature'),
    registerDefinitionProvider: provide('definition'),
    registerReferenceProvider: provide('references'),
    registerRenameProvider: provide('rename'),
    registerDocumentSymbolProvider: provide('symbols'),
    registerWorkspaceSymbolProvider: (p) => { providers.wsymbols = { p }; return { dispose() {} }; },
    registerCodeActionsProvider: provide('actions'),
    registerInlayHintsProvider: provide('inlay'),
  },
  debug: { registerDebugAdapterDescriptorFactory: (t, f) => { factories[t] = f; return { dispose() {} }; } },
  commands: { registerCommand: (n, f) => { commands[n] = f; return { dispose() {} }; } },
};

const resolve = Module._resolveFilename;
Module._resolveFilename = function (request, ...rest) {
  return request === 'vscode' ? 'vscode' : resolve.call(this, request, ...rest);
};
require.cache.vscode = { id: 'vscode', filename: 'vscode', loaded: true, exports: vscode };

// ------------------------------------------------------------ helpers

const token = { isCancellationRequested: false, onCancellationRequested: () => ({ dispose() {} }) };
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function until(what, f, ms = 20000) {
  const t0 = Date.now();
  for (;;) {
    const v = f();
    if (v) return v;
    if (Date.now() - t0 > ms) throw new Error(`no ${what} in ${ms} ms\n${log}`);
    await sleep(10);
  }
}

function doc(file, languageId) {
  let text = fs.readFileSync(file, 'utf8');
  const d = {
    uri: Uri.file(file), fileName: file, languageId, version: 1,
    getText: () => text,
    edit(from, to, s) {
      text = text.replace(from, to);
      return s;
    },
  };
  return d;
}

function at(text, needle, delta = 0) {
  const off = text.indexOf(needle);
  assert(off >= 0, needle);
  const before = text.slice(0, off);
  const line = before.split('\n').length - 1;
  return new Position(line, off - (before.lastIndexOf('\n') + 1) + delta);
}

// ------------------------------------------------------------ the session

(async () => {
  const ext = require('../extension.js');
  const context = { subscriptions: [] };
  await ext.activate(context);
  const steps = [];
  const ok = (s) => { steps.push(s); console.log(`ok  ${s}`); };

  // Which C the extension takes: a project's (and its .h as cpp), not other C.
  const main = doc(path.join(scratch, 'kit/demo-c/main.c'), 'c');
  assert(ext.ours(main));
  assert(ext.ours({ languageId: 'cpp', fileName: '/x/kit/demo-c/a.h', uri: Uri.file(path.join(scratch, 'kit/demo-c/a.h')) }));
  assert(!ext.ours({ languageId: 'c', fileName: '/tmp/x.c', uri: Uri.file(path.join(scratch, 'x.c')) }));
  ok('ordinary C is left alone; a Ferrite project\'s C and headers are served');

  listeners.open.forEach((f) => f(main));
  const uri = main.uri.toString();
  await until('diagnostics of main.c', () => diagnostics.has(uri));
  assert.strictEqual(diagnostics.get(uri).length, 0);
  ok('didOpen -> publishDiagnostics (none)');

  const text = main.getText();
  const P = (n) => providers[n].p;
  const h = await P('hover').provideHover(main, at(text, 'kit_spr_set(slot', 3), token);
  assert(h.contents.value.includes('cost 225..312'), h.contents.value);
  ok('hover: the Kit routine\'s ;@ contract');

  const c = await P('completion').provideCompletionItems(main, at(text, 's->x = x', 3), token, { triggerKind: 1, triggerCharacter: '>' });
  const x = c.items.find((i) => i.label === 'x');
  assert(x && x.kind === 4 && x.range, JSON.stringify(c.items.slice(0, 3)));
  ok(`completion after ->: ${c.items.map((i) => i.label).join(', ')}`);

  const sig = await P('signature').provideSignatureHelp(main, at(text, 'kit_spr_set(slot, x', 18), token);
  const prm = sig.signatures[0].parameters[sig.activeParameter].label;
  assert.strictEqual(sig.signatures[0].label.slice(prm[0], prm[1]), 'uint8_t x');
  ok('signature help: parameter 2 of kit_spr_set');

  const defs = await P('definition').provideDefinition(main, at(text, 'kit_spr_set(slot', 3), token);
  assert(defs[0].uri.toString().endsWith('/kit/sprites.asm'));
  ok(`definition: ${defs.map((d) => path.basename(d.uri.fsPath)).join(', ')}`);

  const refs = await P('references').provideReferences(main, at(text, 'ticks', 1), { includeDeclaration: true }, token);
  assert.strictEqual(refs.length, 2);
  ok('references: 2');

  const syms = await P('symbols').provideDocumentSymbols(main, token);
  assert(syms.some((s) => s.name === 'draw_map' && s.kind === 11 && s.children.length > 0));
  const ws = await providers.wsymbols.p.provideWorkspaceSymbols('spr_set', token);
  assert(ws.some((s) => s.name === 'spr_set'));
  ok(`document symbols: ${syms.length}; workspace symbols for spr_set: ${ws.length}`);

  let err = null;
  try {
    await P('rename').prepareRename(main, at(text, 'kit_setup()', 4), token);
  } catch (e) {
    err = e;
  }
  assert(err && /Game Kit's API/.test(err.message), String(err));
  const pr = await P('rename').prepareRename(main, at(text, 'random_dir();', 2), token);
  assert.strictEqual(pr.placeholder, 'random_dir');
  const we = await P('rename').provideRenameEdits(main, at(text, 'random_dir();', 2), 'pick_dir', token);
  assert.strictEqual(we.edits.length, 3);
  ok('rename: a Kit name refused with the reason; random_dir -> 3 edits');

  // An edit as VS Code sends it: a misspelt call, its error, the quick fix.
  const p = at(text, 'random_dir();', 8);
  main.version = 2;
  main.edit('random_dir();', 'random_dr();');
  listeners.change.forEach((f) => f({ document: main, contentChanges: [{ range: new Range(p, new Position(p.line, p.character + 1)), text: '' }] }));
  const ds = await until('the error', () => (diagnostics.get(uri) || []).find((d) => /random_dr/.test(d.message)));
  const acts = await P('actions').provideCodeActions(main, ds.range, { diagnostics: [ds] }, token);
  const fix = acts.find((a) => /random_dir/.test(a.title));
  assert(fix && fix.isPreferred && fix.edit.edits.length === 1 && fix.diagnostics[0] === ds, JSON.stringify(acts));
  ok(`didChange -> "${ds.message}" -> quick fix "${fix.title}"`);

  // asm: T-states as inlay hints.
  const asm = doc(path.join(scratch, 'kit/demo/main.asm'), 'zx-asm');
  listeners.open.forEach((f) => f(asm));
  await until('diagnostics of main.asm', () => diagnostics.has(asm.uri.toString()));
  const hints = await P('inlay').provideInlayHints(asm, new Range(new Position(0, 0), new Position(500, 0)), token);
  assert(hints.some((x) => x.label === '13/8 T'), JSON.stringify(hints.slice(0, 3)));
  ok(`inlay hints (T-states) in main.asm: ${hints.length}`);

  // The debugger type runs `ferrite --dap`.
  const dap = factories.ferrite.createDebugAdapterDescriptor({});
  assert.deepStrictEqual([dap.command, dap.args], ['ferrite', ['--dap']]);
  ok('debug adapter: ferrite --dap');

  await ext.deactivate();
  assert.strictEqual(warnings.length, 0, warnings.join('\n'));
  ok('deactivate: shutdown and exit');
  fs.rmSync(scratch, { recursive: true, force: true });
  console.log(`smoke: ${steps.length} steps passed`);
})().catch((e) => {
  console.error(e);
  fs.rmSync(scratch, { recursive: true, force: true });
  process.exit(1);
});
