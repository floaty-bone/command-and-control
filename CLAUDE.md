# CLAUDE.md

## Design Philosophy

Prioritize simplicity and intuitiveness in everything you build. Minimalist in philosophy, but not excessively so:
this is a professional tool, and it should show what a professional needs.

**Design for the operator who uses it every day, not the first-time visitor.** A settings page is designed for
someone who will see it once or twice, so it explains itself with big labelled buttons. A professional tool is
learned once and used for hours, so its controls are compact and stay out of the way: a small icon in a panel
header rather than a big button at the bottom, shortcuts, dense lists. Never trade the hundredth use for the first.

- **Simplicity first:** Remove anything that isn't essential. Fewer elements, fewer options, fewer steps.
- **Intuitive by default:** The interface should be self-explanatory. Users shouldn't need instructions to figure out what to do.
- **Clarity and focus:** Use clear hierarchy, consistent patterns so the main action is always obvious.
- **Sensible defaults:** Make the common path effortless. Hide advanced options until they're needed.
- **Polish and consistency:** Keep typography, spacing, color, and interaction behavior uniform across the product.
- **Delight through restraint:** Use subtle, purposeful animation and feedback, never decoration for its own sake.

## UI Design Reference

The look is a desktop professional tool, like VS Code or Adobe's apps, not a phone app. The reference is the
column header and group labels of the Tasks table (ID · Order · Asset · Status · Left, and "Active" / "Recent"):

- **Type:** the interface font at 11px, regular weight. Group labels may be semibold; nothing else is bold or large.
- **Colour:** quiet greys, the brightest text kept for what matters; subtle hairline separators.
- **Density:** one line per item in aligned columns; compact rows.
- **Selection:** a subtle neutral fill, never a saturated blue block.
- **Controls:** small and quiet, sized to the row they sit in.
