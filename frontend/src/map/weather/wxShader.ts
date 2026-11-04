import { Cartesian4, Color, Material } from 'cesium'

/**
 * The weather drawn on the globe (WEATHER_PLAN.md step 2), by the globe's own shader. The pictures carry values,
 * not colours: each pixel's red is the field's value scaled to 0–1 (`wxRange`), its alpha whether there is one. The
 * GPU interpolates the values smoothly between pixels, and this shader sorts each screen pixel into the field's
 * classes (aviation's own: SCT / BKN / OVC, MVFR / IFR / LIFR, light / moderate / severe), with a hairline where a
 * class changes. A field read by its value rather than its class (temperature, the freezing level) is a smooth
 * heatmap instead (`wxMode` 1, colours from `wxRamp`), with its key lines (0 °C) still drawn crisp. Every edge is
 * worked out per screen pixel, like the terrain's contours, so it is crisp at every zoom: no blocks, no haze.
 *
 * The terrain style's ground material includes it (a globe material hides imagery under it); the satellite style
 * gets `weatherMaterial`, translucent over its pictures.
 */

/** The uniforms, with nothing drawn. */
export function wxUniforms() {
  return {
    wxOn: 0,
    // 0: classes from wxStops and wxC0–4; 1: a heatmap, its colour at each value from wxRamp (256 × 1, 0–1 across).
    wxMode: 0,
    wxRamp: Material.DefaultImageId,
    wxWorld: Material.DefaultImageId,
    wxFine: Material.DefaultImageId,
    // West, south, east, north of the fine picture, radians.
    wxFineRect: new Cartesian4(0, 0, 0, 0),
    // The class edges, in the pictures' 0–1 scale, ascending; 2 for none.
    wxStops: new Cartesian4(2, 2, 2, 2),
    wxC0: new Color(0, 0, 0, 0),
    wxC1: new Color(0, 0, 0, 0),
    wxC2: new Color(0, 0, 0, 0),
    wxC3: new Color(0, 0, 0, 0),
    wxC4: new Color(0, 0, 0, 0),
    // x: isoline interval in the 0–1 scale (0 for none); y: isolines' opacity; z: class edges' opacity.
    wxLines: new Cartesian4(0, 0, 0, 0),
    wxLineColor: new Color(1, 1, 1, 1),
  }
}

/** `vec4 wxColor(vec3 positionEC)`: the weather over a point, straight (not premultiplied) colour and opacity. */
export const WX_GLSL = /* glsl */ `
  float wxEdge(float q, float t, float px) {
    return 1.0 - smoothstep(0.5 * px, 1.5 * px, abs(q - t));
  }

  vec4 wxColor(vec3 p) {
    if (wxOn < 0.5) return vec4(0.0);
    // Where this pixel is on the globe: geodetic latitude, near enough for a surface point.
    vec3 w = (czm_inverseView * vec4(p, 1.0)).xyz;
    float lon = atan(w.y, w.x);
    float lat = atan(w.z, length(w.xy) * 0.99330562);
    // Inside the fine grid's box its picture alone (it falls back to the world's where it has no square), the
    // world's everywhere else: one or the other, so there is no seam where they meet.
    vec2 fuv = (vec2(lon, lat) - wxFineRect.xy) / max(wxFineRect.zw - wxFineRect.xy, vec2(1e-6));
    bool inFine = all(greaterThanEqual(fuv, vec2(0.0))) && all(lessThanEqual(fuv, vec2(1.0)));
    vec4 s = inFine ? texture(wxFine, fuv) : texture(wxWorld, vec2(lon / czm_twoPi + 0.5, lat / czm_pi + 0.5));
    if (s.a < 0.5) return vec4(0.0);
    // The value, undone from its neighbours with none (whose red is 0): exact up to the edge of what is held.
    float q = s.r / s.a;
    float px = max(fwidth(q), 1e-5);
    vec4 c = wxC0;
    if (wxMode > 0.5) c = texture(wxRamp, vec2(q, 0.5));
    else {
    c = mix(c, wxC1, smoothstep(wxStops.x - 0.5 * px, wxStops.x + 0.5 * px, q));
    c = mix(c, wxC2, smoothstep(wxStops.y - 0.5 * px, wxStops.y + 0.5 * px, q));
    c = mix(c, wxC3, smoothstep(wxStops.z - 0.5 * px, wxStops.z + 0.5 * px, q));
    c = mix(c, wxC4, smoothstep(wxStops.w - 0.5 * px, wxStops.w + 0.5 * px, q));
    }
    float edge = max(max(wxEdge(q, wxStops.x, px), wxEdge(q, wxStops.y, px)), max(wxEdge(q, wxStops.z, px), wxEdge(q, wxStops.w, px)));
    float line = edge * wxLines.z;
    if (wxLines.x > 0.0) {
      float off = abs(fract(q / wxLines.x + 0.5) - 0.5) * wxLines.x;
      // Faded out before isolines crowd together, as the terrain's contours are.
      float iso = (1.0 - smoothstep(0.5 * px, 1.5 * px, off)) * smoothstep(4.0, 10.0, wxLines.x / px);
      line = max(line, iso * wxLines.y);
    }
    float a = c.a + line * (1.0 - c.a);
    if (a < 1e-4) return vec4(0.0);
    vec3 rgb = (c.rgb * c.a * (1.0 - line) + wxLineColor.rgb * line) / a;
    return vec4(rgb, a);
  }
`

/** The satellite style's: only the weather, translucent over the imagery. */
export function weatherMaterial() {
  return new Material({
    translucent: true,
    fabric: {
      type: 'WeatherOverImagery',
      uniforms: wxUniforms(),
      source: /* glsl */ `
        ${WX_GLSL}
        czm_material czm_getMaterial(czm_materialInput materialInput) {
          czm_material m = czm_getDefaultMaterial(materialInput);
          vec4 w = wxColor(-materialInput.positionToEyeEC);
          m.diffuse = w.rgb;
          m.alpha = w.a;
          return m;
        }
      `,
    },
  })
}
