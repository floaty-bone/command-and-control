import { useEffect, useState } from 'react'
import { useCursor } from '../lib/cursorStore'
import './StatusBar.css'

export default function StatusBar() {
  const cursor = useCursor()
  const [now, setNow] = useState(() => new Date())
  useEffect(() => {
    const t = setInterval(() => setNow(new Date()), 1000)
    return () => clearInterval(t)
  }, [])
  return (
    <footer className="statusbar">
      <span className="statusbar__item">
        <span className="dot dot--active" /> Connected
      </span>
      <span className="mono statusbar__item">
        {cursor ? `${cursor.lat.toFixed(4)}, ${cursor.lon.toFixed(4)}` : '—'}
      </span>
      <span className="mono statusbar__item">{now.toISOString().slice(11, 19)} UTC</span>
    </footer>
  )
}
