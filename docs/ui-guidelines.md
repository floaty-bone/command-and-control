# UI guidelines

How the operator console looks and behaves. Every change to the console is held to this page; reviewers point to it.

## Design Philosophy

Prioritize simplicity and intuitiveness in everything you build. Minimalist in philosophy, but not excessively so:
this is a professional tool, and it should show what a professional needs.

**Design for the operator who uses it every day, not the first-time visitor.** A settings page is designed for
someone who will see it once or twice, so it explains itself with big labelled buttons. A professional tool is
learned once and used for hours, so its controls are compact and stay out of the way: a small icon in a panel
header rather than a big button at the bottom, shortcuts, dense lists. Never trade the hundredth use for the first.

**Inspired by Ableton Live and Steinberg Cubase.** They are references for feel, visuals and philosophy only.
Never copy their music-specific elements, such as transport bars, faders, meters, piano rolls or clip grids.
This is a command-and-control tool, not a DAW.

- **Ableton Live: every pixel intentional.** Live is the primary model. It is a dense, flat, quiet surface where
  every line, gap and colour earns its place and sits on the grid. There is no stray padding, decorative shadow,
  gradient or rounded card. Controls are tiny and sit inline with their data. They show their own state (lit, dim,
  filled), and colour is spent so sparingly that anything lit means something. If you can't say why a pixel is
  there, remove it.
- **Cubase: depth without clutter.** Cubase shows how a deep professional tool stays orderly. It uses fixed zones
  around one main view, an inspector for whatever is selected, and every feature one click away without leaving
  the window.

- **Simplicity first:** Remove anything that isn't essential. Fewer elements, fewer options, fewer steps.
- **Intuitive by default:** The interface should be self-explanatory. Users shouldn't need instructions to figure out what to do.
- **Clarity and focus:** Use clear hierarchy, consistent patterns so the main action is always obvious.
- **Sensible defaults:** Make the common path effortless. Hide advanced options until they're needed.
- **Polish and consistency:** Keep typography, spacing, color, and interaction behavior uniform across the product.
- **Delight through restraint:** Use subtle, purposeful animation and feedback, never decoration for its own sake.

## UI Design Reference

The look is Ableton Live first, then Cubase: a flat, dense, desktop professional tool, not a phone app. VS Code and
Adobe's apps are secondary references. In this codebase, the reference is the column header and group labels of
the Tasks table (ID · Order · Asset · Status · Left, and "Active" / "Recent"):

- **Type:** the interface font at 11px, regular weight. Group labels may be semibold; nothing else is bold or large.
- **Colour:** quiet greys, the brightest text kept for what matters; subtle hairline separators.
- **Density:** one line per item in aligned columns; compact rows.
- **Selection:** a subtle neutral fill, never a saturated blue block.
- **Controls:** small and quiet, sized to the row they sit in; a control shows its own state.
- **Surfaces:** flat. Panels are set apart by a shade of grey and a hairline, never by shadows, gradients or rounded cards.
- **Accent:** one restrained accent colour, only for what is live or switched on.
