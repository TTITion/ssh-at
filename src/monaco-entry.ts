// Local Monaco entry point.
//
// This mirrors `monaco-editor/esm/vs/editor/editor.main.js` but deliberately
// omits the css / html / json / typescript language contributions and the ~80
// basic-languages grammars. The app only ever opens the plaintext SSH config
// editor, so dropping them keeps a single generic editor worker in the bundle
// instead of also emitting json.worker / css.worker / html.worker / ts.worker
// (the ts worker alone is ~6.7 MB) plus their main-thread language services.
//
// Keep the side-effect imports below in sync with editor.main.js so that
// editor features (find, suggest, quick access, codicon icons) stay intact.
import 'monaco-editor/esm/vs/editor/editor.all.js'
import 'monaco-editor/esm/vs/editor/common/standaloneStrings.js'
import 'monaco-editor/esm/vs/base/browser/ui/codicons/codicon/codicon.css'
import 'monaco-editor/esm/vs/base/browser/ui/codicons/codicon/codicon-modifiers.css'
import 'monaco-editor/esm/vs/editor/standalone/browser/iPadShowKeyboard/iPadShowKeyboard.js'
import 'monaco-editor/esm/vs/editor/standalone/browser/inspectTokens/inspectTokens.js'
import 'monaco-editor/esm/vs/editor/standalone/browser/quickAccess/standaloneHelpQuickAccess.js'
import 'monaco-editor/esm/vs/editor/standalone/browser/quickAccess/standaloneGotoLineQuickAccess.js'
import 'monaco-editor/esm/vs/editor/standalone/browser/quickAccess/standaloneGotoSymbolQuickAccess.js'
import 'monaco-editor/esm/vs/editor/standalone/browser/quickAccess/standaloneCommandsQuickAccess.js'
import 'monaco-editor/esm/vs/editor/standalone/browser/referenceSearch/standaloneReferenceSearch.js'
import 'monaco-editor/esm/vs/editor/standalone/browser/toggleHighContrast/toggleHighContrast.js'

export * from 'monaco-editor/esm/vs/editor/editor.api.js'
