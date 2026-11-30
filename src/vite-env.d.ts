/// <reference types="vite/client" />

// Monaco's `editor.all.js` is a side-effect-only module without its own type
// declaration; it is imported by src/monaco-entry.ts.
declare module 'monaco-editor/esm/vs/editor/editor.all.js'
