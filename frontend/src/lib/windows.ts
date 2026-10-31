// Views that open as windows of their own, to sit on another screen of a multi-monitor station. Each
// is the app's own page with `?view=`, so it is a full client of the node; main.tsx picks the view.

/** Opens an asset's telemetry in its own window, or brings that window forward if it is already open. */
export function openTelemetryWindow(assetId: string) {
  const url = new URL(location.href)
  url.searchParams.set('view', 'telemetry')
  url.searchParams.set('asset', assetId)
  // One window per asset: opening it again focuses it rather than stacking another.
  window.open(url.toString(), `telemetry-${assetId}`, 'popup,width=400,height=960')?.focus()
}
