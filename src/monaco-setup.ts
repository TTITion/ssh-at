import { loader } from '@monaco-editor/react'
import * as monaco from './monaco-entry'
import editorWorker from 'monaco-editor/esm/vs/editor/editor.worker?worker'

const monacoHost = self as unknown as {
  MonacoEnvironment: { getWorker: (workerId: string, label: string) => Worker }
}

// The app only ships the plaintext config editor, so the single generic editor
// worker is enough. Dropping the json/css/html/ts workers also removes the
// language-service code (and its generic network stack) from the bundle.
monacoHost.MonacoEnvironment = {
  getWorker(): Worker {
    return new editorWorker()
  },
}

// Bind the React wrapper to the bundled Monaco instance so it never injects a CDN script tag.
// The cast only drops the language-service members (css/html/json/typescript) that
// src/monaco-entry.ts intentionally leaves out.
loader.config({ monaco: monaco as unknown as typeof import('monaco-editor') })
