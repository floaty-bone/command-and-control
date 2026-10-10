import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import './index.css'
import App from './App.tsx'

// Persistent tile cache (see public/tile-sw.js).
if ('serviceWorker' in navigator) {
  navigator.serviceWorker.register('/tile-sw.js').catch(() => {})
}

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
)
