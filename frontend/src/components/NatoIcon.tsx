import { useEffect, useState } from 'react'

/**
 * A NATO symbol for the inspector's header (IDENTITY_PLAN step 5): the 2525C frame and icon as a thin outline in the
 * colour of its identity, the symbol id in its title. `milsymbol` is loaded on first use; until then, nothing.
 */
export default function NatoIcon({ sidc, color }: { sidc: string; color: string }) {
  const [svg, setSvg] = useState('')
  useEffect(() => {
    let live = true
    void import('milsymbol').then(({ default: ms }) => {
      if (!live) return
      const s = new ms.Symbol(sidc, { size: 11, frame: true, fill: false, icon: true, monoColor: color, outlineWidth: 0, infoFields: false, strokeWidth: 5 })
      setSvg(s.isValid() ? s.asSVG() : '')
    })
    return () => {
      live = false
    }
  }, [sidc, color])
  return <span className="nato-icon" title={sidc} aria-label={`NATO symbol ${sidc}`} dangerouslySetInnerHTML={{ __html: svg }} />
}
