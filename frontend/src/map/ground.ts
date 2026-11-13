import { Color, Material } from 'cesium'
import { WX_GLSL, wxUniforms } from './weather/wxShader'

/**
 * The terrain style's ground, drawn entirely by the globe's shader: one grey, shaded by the slope
 * of each terrain facet, with contour lines every 50 m and a stronger one every 250 m.
 *
 * Nothing here is a texture. Lines are computed per pixel from the height, antialiased to exactly
 * one pixel and faded out before they crowd together, so they stay sharp at every zoom and there
 * is never a coarse tile on screen waiting to be replaced by a sharper one.
 *
 * The weather, when drawn (WEATHER_PLAN.md step 2), is blended over it here too (`wxShader.ts`): a globe material
 * replaces the imagery under it, so a drape can't be an imagery layer in this style. Off (`wxOn` 0) the ground is
 * exactly as before.
 */
export function groundMaterial(exaggeration: number) {
  return new Material({
    translucent: false,
    fabric: {
      type: 'TerrainGround',
      uniforms: {
        base: Color.fromCssColorString('#5a5a60'),
        line: Color.fromCssColorString('#f5f5f7'),
        horizon: Color.fromCssColorString('#1c1c1f'),
        exaggeration,
        // The camera's height above the ground under it, in drawn metres, set every frame (MapView).
        eyeM: 8800,
        // The operator's brightness, 1 as tuned.
        brightness: 1,
        // 1 to draw the contour lines, 0 for bare ground.
        contours: 1,
        // The weather, drawn only while wxOn is 1.
        ...wxUniforms(),
      },
      source: /* glsl */ `
        ${WX_GLSL}

        // Opacity of a contour line every interval metres, one widthPx wide, at height h.
        float contour(float h, float interval, float widthPx) {
          float perPixel = max(fwidth(h), 1e-4); // metres of height per screen pixel, here
          float off = abs(fract(h / interval + 0.5) - 0.5) * interval; // metres to the nearest line
          float edge = 0.5 * widthPx * perPixel;
          float alpha = 1.0 - smoothstep(edge - 0.5 * perPixel, edge + 0.5 * perPixel, off);
          // Lines fewer than a few pixels apart would merge into a grey wash: fade them first.
          return alpha * smoothstep(3.0, 8.0, interval / perPixel);
        }

        czm_material czm_getMaterial(czm_materialInput materialInput) {
          czm_material m = czm_getDefaultMaterial(materialInput);
          vec3 p = -materialInput.positionToEyeEC;

          // The facet's own normal, from how the position changes across the screen: the
          // heightmap terrain carries no vertex normals, and a flat-shaded facet reads as form
          // without pretending to be lit like real ground.
          vec3 n = normalize(cross(dFdx(p), dFdy(p)));
          if (dot(n, materialInput.positionToEyeEC) < 0.0) n = -n;
          float lit = clamp(dot(n, czm_lightDirectionEC), 0.0, 1.0);
          vec3 color = base.rgb * mix(0.62, 1.12, lit);

          float h = materialInput.height / exaggeration; // true metres
          color = mix(color, line.rgb, 0.1 * contours * contour(h, 50.0, 1.0));
          color = mix(color, line.rgb, 0.28 * contours * contour(h, 250.0, 1.0));

          // The sea: its lighter grey is the 0 m contour covering the flat sea. The node sets the
          // sea to exactly 0 m from GLO-30's water mask and keeps all land, below sea level too,
          // at least 1 m away from 0 (weather/maptiles.rs, overview.rs). So the sea is
          // only what sits within SEA_M of 0, lit as flat ground, with one crisp antialiased
          // shore. Height alone can't tell: it put false islands offshore, flooded low towns, and
          // would drown every inland basin below sea level.
          const float SEA_M = 0.5;
          float perPx = max(fwidth(h), 1e-4);
          float sea = 1.0 - smoothstep(SEA_M - 0.5 * perPx, SEA_M + 0.5 * perPx, abs(h));
          sea *= 1.0 - step(1e-4, fwidth(h)); // flat ground only
          vec3 up = normalize(czm_viewRotation * normalize((czm_inverseView * vec4(p, 1.0)).xyz));
          float flatLit = clamp(dot(up, czm_lightDirectionEC), 0.0, 1.0);
          vec3 seaColor = base.rgb * mix(0.62, 1.12, flatLit);
          seaColor = mix(mix(seaColor, line.rgb, 0.1), line.rgb, 0.28);
          color = mix(color, seaColor, sea);

          // Far ground sinks toward the background, so ridgelines stack up in depth. In multiples of the
          // camera's height, not in kilometres: at the operating view's ~9 km that is the 25-200 km it was
          // tuned at, and the map is lit the same at every zoom instead of darkening as the camera rises.
          float far = smoothstep(2.9 * eyeM, 23.0 * eyeM, length(p));
          m.diffuse = mix(color, horizon.rgb, 0.7 * far) * brightness;
          vec4 wx = wxColor(p);
          m.diffuse = mix(m.diffuse, wx.rgb, wx.a);
          m.alpha = 1.0;
          return m;
        }
      `,
    },
  })
}
