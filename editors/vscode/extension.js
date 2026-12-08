// Ferrite for VS Code: the language service (zx-lang-server, LSP) for Z80
// assembler, C and BASIC in Ferrite game projects, and the `ferrite`
// debugger type (`ferrite --dap`). Plain JavaScript on the VS Code API: no
// npm install, no bundler. docs/studio/EDITORS.md has the set-up.
'use strict';

const fs = require('fs');
const path = require('path');
const vscode = require('vscode');
const { Client } = require('./client');

const MANIFEST = 'ferrite-game.toml';
const SELECTOR = [
  { language: 'zx-asm' },
  { language: 'zx-basic' },
  // C in Ferrite projects only (see `ours`): ordinary C is left alone.
  { language: 'c', scheme: 'file' },
  // VS Code calls `.h` C++.
  { language: 'cpp', scheme: 'file', pattern: '**/*.h' },
];

let client = null;
let output = null;
let diagnostics = null;
const opened = new Set();
const inlayChanged = new vscode.EventEmitter();
const projectOf = new Map();

function config() {
  return vscode.workspace.getConfiguration('ferrite');
}

/** The folder with ferrite-game.toml above `file` (cached), or null. */
function projectFolder(file) {
  let dir = path.dirname(file);
  const seen = [];
  for (;;) {
    if (projectOf.has(dir)) break;
    seen.push(dir);
    if (fs.existsSync(path.join(dir, MANIFEST))) {
      projectOf.set(dir, dir);
      break;
    }
    const up = path.dirname(dir);
    if (up === dir) {
      projectOf.set(dir, null);
      break;
    }
    dir = up;
  }
  const found = projectOf.get(dir);
  for (const d of seen) projectOf.set(d, found);
  return found;
}

/**
 * Documents the server gets: Ferrite's asm and BASIC everywhere; C and
 * headers only in a Ferrite project (`ferrite.c.everywhere` for all).
 */
function ours(doc) {
  if (doc.languageId === 'zx-asm' || doc.languageId === 'zx-basic') return true;
  const isC = doc.languageId === 'c' || (doc.languageId === 'cpp' && doc.fileName.toLowerCase().endsWith('.h'));
  if (!isC || doc.uri.scheme !== 'file') return false;
  return config().get('c.everywhere', false) || projectFolder(doc.uri.fsPath) !== null;
}

// ------------------------------------------------------------ conversions

const pos = (p) => ({ line: p.line, character: p.character });
const toPos = (j) => new vscode.Position(j.line, j.character);
const toRange = (j) => new vscode.Range(toPos(j.start), toPos(j.end));
const toLocation = (j) => new vscode.Location(vscode.Uri.parse(j.uri), toRange(j.range));
const docParams = (doc, p) => ({ textDocument: { uri: doc.uri.toString() }, position: pos(p) });

function markup(m) {
  if (!m) return undefined;
  if (typeof m === 'string') return m;
  return m.kind === 'markdown' ? new vscode.MarkdownString(m.value) : m.value;
}

function toWorkspaceEdit(j) {
  const edit = new vscode.WorkspaceEdit();
  for (const [uri, edits] of Object.entries((j && j.changes) || {})) {
    for (const e of edits) edit.replace(vscode.Uri.parse(uri), toRange(e.range), e.newText);
  }
  return edit;
}

function toDiagnostic(d) {
  const x = new vscode.Diagnostic(toRange(d.range), d.message, d.severity === 1 ? vscode.DiagnosticSeverity.Error : vscode.DiagnosticSeverity.Warning);
  x.source = d.source;
  if (d.code !== undefined) x.code = d.code;
  return x;
}

function toDocSymbol(s) {
  const x = new vscode.DocumentSymbol(s.name, s.detail || '', s.kind - 1, toRange(s.range), toRange(s.selectionRange));
  x.children = (s.children || []).map(toDocSymbol);
  return x;
}

/** A request for a document the server has; null when it has not or the answer was cancelled. */
async function ask(doc, method, params, token) {
  if (!client || !opened.has(doc.uri.toString())) return null;
  try {
    return await client.request(method, params, token);
  } catch (e) {
    if (e.code === -32800 || (token && token.isCancellationRequested)) return null;
    throw e;
  }
}

// ------------------------------------------------------------ the server

function open(doc) {
  if (!client || !ours(doc)) return;
  const uri = doc.uri.toString();
  if (opened.has(uri)) return;
  opened.add(uri);
  client.notify('textDocument/didOpen', { textDocument: { uri, languageId: doc.languageId, version: doc.version, text: doc.getText() } });
}

function close(doc) {
  const uri = doc.uri.toString();
  if (!client || !opened.delete(uri)) return;
  client.notify('textDocument/didClose', { textDocument: { uri } });
  diagnostics.delete(doc.uri);
}

function start(context) {
  const command = config().get('server.path', 'zx-lang-server');
  const folders = (vscode.workspace.workspaceFolders || []).map((f) => ({ uri: f.uri.toString(), name: f.name }));
  output.appendLine(`starting ${command}`);
  const c = new Client(command, [], { env: process.env });
  client = c;
  c.onLog = (s) => output.append(s);
  c.onExit = (err, code) => {
    if (client !== c) return;
    client = null;
    opened.clear();
    const msg = err && err.code === 'ENOENT'
      ? `Ferrite: ${command} was not found. Build it (cargo build --release -p zx-lang-lsp) and set "ferrite.server.path".`
      : `Ferrite: the language server stopped (${code}). "Ferrite: Restart the language server" starts it again.`;
    vscode.window.showWarningMessage(msg);
    output.appendLine(String(err));
  };
  c.onNotification = (method, params) => {
    if (method === 'textDocument/publishDiagnostics') {
      diagnostics.set(vscode.Uri.parse(params.uri), params.diagnostics.map(toDiagnostic));
    } else if (method === 'window/logMessage' || method === 'window/showMessage') {
      output.appendLine(params.message);
    }
  };
  c.onRequest = (method) => {
    if (method === 'workspace/inlayHint/refresh') {
      inlayChanged.fire();
      return null;
    }
    throw new Error(`${method} is not supported by this client`);
  };
  const init = c.request('initialize', {
    processId: process.pid,
    clientInfo: { name: 'Ferrite for VS Code', version: '0.1.0' },
    rootUri: folders.length ? folders[0].uri : null,
    workspaceFolders: folders.length ? folders : null,
    initializationOptions: { buildOnSave: config().get('buildOnSave', true) },
    capabilities: {
      general: { positionEncodings: ['utf-16'] },
      textDocument: {
        synchronization: { didSave: true, dynamicRegistration: false },
        hover: { contentFormat: ['markdown', 'plaintext'] },
        completion: { completionItem: { snippetSupport: false } },
        signatureHelp: { signatureInformation: { parameterInformation: { labelOffsetSupport: true } } },
        documentSymbol: { hierarchicalDocumentSymbolSupport: true },
        rename: { prepareSupport: true },
        codeAction: { codeActionLiteralSupport: { codeActionKind: { valueSet: ['quickfix'] } } },
        inlayHint: {},
        publishDiagnostics: { versionSupport: true },
      },
      workspace: { inlayHint: { refreshSupport: true }, workspaceFolders: true, symbol: {} },
    },
  });
  return init.then(
    () => {
      c.notify('initialized', {});
      vscode.workspace.textDocuments.forEach(open);
    },
    (e) => output.appendLine(`initialize failed: ${e}`),
  );
}

async function stop() {
  const c = client;
  client = null;
  opened.clear();
  if (diagnostics) diagnostics.clear();
  if (c) await c.stop();
}

// ------------------------------------------------------------ activate

function activate(context) {
  output = vscode.window.createOutputChannel('Ferrite');
  diagnostics = vscode.languages.createDiagnosticCollection('ferrite');
  const sub = (d) => context.subscriptions.push(d);
  sub(output);
  sub(diagnostics);

  sub(vscode.workspace.onDidOpenTextDocument(open));
  sub(vscode.workspace.onDidCloseTextDocument(close));
  sub(vscode.workspace.onDidChangeTextDocument((e) => {
    const uri = e.document.uri.toString();
    if (!client || !opened.has(uri) || e.contentChanges.length === 0) return;
    client.notify('textDocument/didChange', {
      textDocument: { uri, version: e.document.version },
      contentChanges: e.contentChanges.map((c) => ({ range: { start: pos(c.range.start), end: pos(c.range.end) }, text: c.text })),
    });
  }));
  sub(vscode.workspace.onDidSaveTextDocument((doc) => {
    const uri = doc.uri.toString();
    if (client && opened.has(uri)) client.notify('textDocument/didSave', { textDocument: { uri } });
  }));

  sub(vscode.languages.registerHoverProvider(SELECTOR, {
    async provideHover(doc, p, token) {
      const h = await ask(doc, 'textDocument/hover', docParams(doc, p), token);
      return h ? new vscode.Hover(markup(h.contents), h.range ? toRange(h.range) : undefined) : null;
    },
  }));

  sub(vscode.languages.registerCompletionItemProvider(SELECTOR, {
    async provideCompletionItems(doc, p, token, ctx) {
      const params = docParams(doc, p);
      params.context = { triggerKind: ctx.triggerKind + 1, triggerCharacter: ctx.triggerCharacter };
      const r = await ask(doc, 'textDocument/completion', params, token);
      if (!r) return null;
      const items = (Array.isArray(r) ? r : r.items).map((i) => {
        const x = new vscode.CompletionItem(i.label, (i.kind || 1) - 1);
        x.detail = i.detail;
        x.sortText = i.sortText;
        x.filterText = i.filterText;
        if (i.textEdit) {
          x.range = toRange(i.textEdit.range);
          x.insertText = i.textEdit.newText;
        } else if (i.insertText !== undefined) {
          x.insertText = i.insertText;
        }
        return x;
      });
      return new vscode.CompletionList(items, !!r.isIncomplete);
    },
  }, '.', '>', '#'));

  sub(vscode.languages.registerSignatureHelpProvider(SELECTOR, {
    async provideSignatureHelp(doc, p, token) {
      const r = await ask(doc, 'textDocument/signatureHelp', docParams(doc, p), token);
      if (!r || !r.signatures || !r.signatures.length) return null;
      const h = new vscode.SignatureHelp();
      h.signatures = r.signatures.map((s) => {
        const x = new vscode.SignatureInformation(s.label, markup(s.documentation));
        x.parameters = (s.parameters || []).map((q) => new vscode.ParameterInformation(q.label));
        if (s.activeParameter !== undefined) x.activeParameter = s.activeParameter;
        return x;
      });
      h.activeSignature = r.activeSignature || 0;
      // None highlighted: an index past the last parameter.
      h.activeParameter = r.activeParameter === undefined ? h.signatures[0].parameters.length : r.activeParameter;
      return h;
    },
  }, { triggerCharacters: ['(', ','], retriggerCharacters: [','] }));

  sub(vscode.languages.registerDefinitionProvider(SELECTOR, {
    async provideDefinition(doc, p, token) {
      const r = await ask(doc, 'textDocument/definition', docParams(doc, p), token);
      return r ? r.map(toLocation) : null;
    },
  }));

  sub(vscode.languages.registerReferenceProvider(SELECTOR, {
    async provideReferences(doc, p, ctx, token) {
      const params = docParams(doc, p);
      params.context = { includeDeclaration: ctx.includeDeclaration };
      const r = await ask(doc, 'textDocument/references', params, token);
      return r ? r.map(toLocation) : null;
    },
  }));

  sub(vscode.languages.registerRenameProvider(SELECTOR, {
    async prepareRename(doc, p, token) {
      // The server's reason (a Kit name, a generated one) is the message shown.
      const r = await ask(doc, 'textDocument/prepareRename', docParams(doc, p), token);
      if (!r) throw new Error('Nothing to rename here.');
      return { range: toRange(r.range), placeholder: r.placeholder };
    },
    async provideRenameEdits(doc, p, newName, token) {
      const params = docParams(doc, p);
      params.newName = newName;
      const r = await ask(doc, 'textDocument/rename', params, token);
      return r ? toWorkspaceEdit(r) : null;
    },
  }));

  sub(vscode.languages.registerDocumentSymbolProvider(SELECTOR, {
    async provideDocumentSymbols(doc, token) {
      const r = await ask(doc, 'textDocument/documentSymbol', { textDocument: { uri: doc.uri.toString() } }, token);
      return r ? r.map(toDocSymbol) : null;
    },
  }));

  sub(vscode.languages.registerWorkspaceSymbolProvider({
    async provideWorkspaceSymbols(query, token) {
      if (!client) return [];
      try {
        const r = await client.request('workspace/symbol', { query }, token);
        return (r || []).map((s) => new vscode.SymbolInformation(s.name, s.kind - 1, s.containerName || '', toLocation(s.location)));
      } catch (e) {
        return [];
      }
    },
  }));

  sub(vscode.languages.registerCodeActionsProvider(SELECTOR, {
    async provideCodeActions(doc, range, ctx, token) {
      const params = {
        textDocument: { uri: doc.uri.toString() },
        range: { start: pos(range.start), end: pos(range.end) },
        context: { diagnostics: [] },
      };
      const r = await ask(doc, 'textDocument/codeAction', params, token);
      if (!r) return null;
      return r.map((a) => {
        const x = new vscode.CodeAction(a.title, vscode.CodeActionKind.QuickFix);
        x.edit = toWorkspaceEdit(a.edit);
        x.isPreferred = !!a.isPreferred;
        // The editor's own diagnostic objects (the lightbulb's link).
        const mine = diagnostics.get(doc.uri) || [];
        x.diagnostics = (a.diagnostics || []).map((d) => mine.find((m) => m.message === d.message && m.range.start.line === d.range.start.line) || toDiagnostic(d));
        return x;
      });
    },
  }, { providedCodeActionKinds: [vscode.CodeActionKind.QuickFix] }));

  sub(vscode.languages.registerInlayHintsProvider(SELECTOR, {
    onDidChangeInlayHints: inlayChanged.event,
    async provideInlayHints(doc, range, token) {
      if (!config().get('tstates', true)) return [];
      const r = await ask(doc, 'textDocument/inlayHint', { textDocument: { uri: doc.uri.toString() }, range: { start: pos(range.start), end: pos(range.end) } }, token);
      return (r || []).map((h) => {
        const x = new vscode.InlayHint(toPos(h.position), h.label);
        x.paddingLeft = !!h.paddingLeft;
        x.tooltip = h.tooltip;
        return x;
      });
    },
  }));

  // The debugger: Ferrite's own adapter (`ferrite --dap`, docs/studio/DAP.md).
  sub(vscode.debug.registerDebugAdapterDescriptorFactory('ferrite', {
    createDebugAdapterDescriptor() {
      return new vscode.DebugAdapterExecutable(config().get('debugger.path', 'ferrite'), ['--dap']);
    },
  }));

  sub(vscode.commands.registerCommand('ferrite.restartServer', async () => {
    await stop();
    await start(context);
  }));
  sub(vscode.workspace.onDidChangeConfiguration(async (e) => {
    if (e.affectsConfiguration('ferrite.server') || e.affectsConfiguration('ferrite.c') || e.affectsConfiguration('ferrite.buildOnSave')) {
      await stop();
      await start(context);
    } else if (e.affectsConfiguration('ferrite.tstates')) {
      inlayChanged.fire();
    }
  }));
  sub({ dispose: () => { stop(); } });
  return start(context);
}

function deactivate() {
  return stop();
}

module.exports = { activate, deactivate, ours, projectFolder };
