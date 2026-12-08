" A headless smoke test of zx-lang-server through Vim 9's LSP channel mode
" (`job_start` with in_mode/out_mode 'lsp': Vim's own JSON-RPC framing; Vim
" has no full LSP client built in). No vimrc, no viminfo; nothing of the
" user's is read or written. From docs/studio/EDITORS.md:
"
"   d=$(mktemp -d) && cp -r games/kit "$d/kit" && rm -rf "$d"/kit/*/build
"   SMOKE_DIR=$d SMOKE_SERVER=$PWD/target/release/zx-lang-server \
"     vim -u NONE -i NONE -N -es -S editors/vim/smoke.vim
"   cat "$d/result.txt" && rm -rf "$d"
let s:dir = $SMOKE_DIR
let s:out = []
let s:notes = []
func! OnMsg(ch, msg)
  call add(s:notes, a:msg)
endfunc
func! Log(s)
  call add(s:out, a:s)
endfunc
let s:job = job_start([$SMOKE_SERVER], {'in_mode': 'lsp', 'out_mode': 'lsp', 'err_io': 'null', 'callback': 'OnMsg', 'env': {'ZX_LANG_SERVER_CACHE': s:dir . '/cache'}})
let s:ch = job_getchannel(s:job)
let s:init = ch_evalexpr(s:ch, {'method': 'initialize', 'params': {'processId': getpid(), 'rootUri': 'file://' . s:dir . '/kit', 'capabilities': {'general': {'positionEncodings': ['utf-32', 'utf-16']}}}})
call Log('initialize: positionEncoding=' . s:init.result.capabilities.positionEncoding . ' hover=' . s:init.result.capabilities.hoverProvider)
call ch_sendexpr(s:ch, {'method': 'initialized', 'params': {}})
let s:file = s:dir . '/kit/demo-c/main.c'
let s:uri = 'file://' . s:file
let s:lines = readfile(s:file)
call ch_sendexpr(s:ch, {'method': 'textDocument/didOpen', 'params': {'textDocument': {'uri': s:uri, 'languageId': 'c', 'version': 1, 'text': join(s:lines, "\n") . "\n"}}})
func! WaitDiag(version)
  for i in range(300)
    for m in s:notes
      if get(m, 'method', '') == 'textDocument/publishDiagnostics' && m.params.uri == s:uri && get(m.params, 'version', -1) == a:version
        return m.params.diagnostics
      endif
    endfor
    sleep 20m
  endfor
  return v:null
endfunc
let s:d = WaitDiag(1)
call Log('diagnostics v1: ' . len(s:d))
let s:l = match(s:lines, 'kit_spr_set(slot')
let s:c = stridx(s:lines[s:l], 'kit_spr_set') + 3
let s:pos = {'line': s:l, 'character': s:c}
let s:h = ch_evalexpr(s:ch, {'method': 'textDocument/hover', 'params': {'textDocument': {'uri': s:uri}, 'position': s:pos}})
call Log('hover: ' . split(s:h.result.contents.value, "\n")[0])
let s:def = ch_evalexpr(s:ch, {'method': 'textDocument/definition', 'params': {'textDocument': {'uri': s:uri}, 'position': s:pos}})
call Log('definition: ' . fnamemodify(s:def.result[0].uri, ':t') . ':' . (s:def.result[0].range.start.line + 1))
let s:sl = match(s:lines, 's->x = x')
let s:comp = ch_evalexpr(s:ch, {'method': 'textDocument/completion', 'params': {'textDocument': {'uri': s:uri}, 'position': {'line': s:sl, 'character': stridx(s:lines[s:sl], 's->x') + 3}}})
call Log('completion after ->: ' . join(map(copy(s:comp.result.items), 'v:val.label'), ' '))
let s:rl = match(s:lines, 'random_dir();')
let s:rpos = {'line': s:rl, 'character': stridx(s:lines[s:rl], 'random_dir') + 2}
let s:ren = ch_evalexpr(s:ch, {'method': 'textDocument/rename', 'params': {'textDocument': {'uri': s:uri}, 'position': s:rpos, 'newName': 'pick_dir'}})
call Log('rename random_dir: ' . len(s:ren.result.changes[s:uri]) . ' edits')
" An edit: the misspelt call, then its diagnostics at version 2.
let s:c0 = stridx(s:lines[s:rl], 'random_dir') + 8
call ch_sendexpr(s:ch, {'method': 'textDocument/didChange', 'params': {'textDocument': {'uri': s:uri, 'version': 2}, 'contentChanges': [{'range': {'start': {'line': s:rl, 'character': s:c0}, 'end': {'line': s:rl, 'character': s:c0 + 1}}, 'text': ''}]}})
let s:d2 = WaitDiag(2)
call Log('diagnostics v2: ' . (s:d2 is v:null ? 'none' : s:d2[0].message))
let s:acts = ch_evalexpr(s:ch, {'method': 'textDocument/codeAction', 'params': {'textDocument': {'uri': s:uri}, 'range': s:d2[0].range, 'context': {'diagnostics': s:d2}}})
call Log('quick fix: ' . s:acts.result[0].title)
let s:asm = s:dir . '/kit/demo/main.asm'
call ch_sendexpr(s:ch, {'method': 'textDocument/didOpen', 'params': {'textDocument': {'uri': 'file://' . s:asm, 'languageId': 'asm', 'version': 1, 'text': join(readfile(s:asm), "\n") . "\n"}}})
let s:ih = ch_evalexpr(s:ch, {'method': 'textDocument/inlayHint', 'params': {'textDocument': {'uri': 'file://' . s:asm}, 'range': {'start': {'line': 0, 'character': 0}, 'end': {'line': 400, 'character': 0}}}})
call Log('inlay hints in main.asm: ' . len(s:ih.result) . ', e.g. ' . s:ih.result[0].label . ' / ' . s:ih.result[5].label)
let s:sd = ch_evalexpr(s:ch, {'method': 'shutdown'})
call Log('shutdown: ' . string(s:sd.result))
call ch_sendexpr(s:ch, {'method': 'exit'})
for i in range(100)
  if job_status(s:job) != 'run' | break | endif
  sleep 20m
endfor
call Log('server: ' . job_status(s:job) . ', exit code ' . job_info(s:job).exitval)
call writefile(s:out, s:dir . '/result.txt')
qa!
