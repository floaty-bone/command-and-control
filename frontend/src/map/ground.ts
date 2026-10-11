import { Color, Material } from 'cesium'

/**
 * The terrain style's ground, drawn entirely by the globe's shader: one grey, shaded by the slope
 * of each terrain facet, with contour lines every 50 m and a stronger one every 250 m.
 *
 * Nothing here is a texture. Lines are computed per pixel from the height, antialiased to exactly
 * one pixel and faded out before they crowd together, so they stay sharp at every zoom and there
 * is never a coarse tile on screen waiting to be replaced by a sharper one.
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
      },
      source: /* glsl */ `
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
          color = mix(color, line.rgb, 0.1 * contour(h, 50.0, 1.0));
          color = mix(color, line.rgb, 0.28 * contour(h, 250.0, 1.0));

          // Far ground sinks toward the background, so ridgelines stack up in depth.
          float far = smoothstep(25000.0, 200000.0, length(p));
          m.diffuse = mix(color, horizon.rgb, 0.7 * far);
          m.alpha = 1.0;
          return m;
        }
      `,
    },
  })
}
