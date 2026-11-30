import React from 'react'
import ReactDOM from 'react-dom/client'
import './monaco-setup'
import App from './App'
import './styles/index.css'
import './i18n'

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    <App />
  </React.StrictMode>,
)
