import { Color, Event, Material, type MaterialProperty } from 'cesium'

/**
 * The zone outline's material. Cesium's own solid and dash polyline materials have hard edges:
 * a pixel is either in the line or out, so a thin line steps along diagonals and dashes end in
 * a staircase. This one fades coverage across the line's width and over each dash end, per pixel,
 * so a hairline stays smooth however closely it is looked at.
 *
 * `dashLength` 0 is a solid line. `dashPattern` is Cesium's own: 16 bits, one per sixteenth of a
 * dash, lowest bit first, set bits drawn.
 */
const TYPE = 'ZoneLine'

// Cesium has no public way to register a material type; this is the cache Material.fromType reads,
// and the entity API can only reach a material through its type name.
const cache = (Material as unknown as { _materialCache: { addMaterial(type: string, value: object): void } })._materialCache

cache.addMaterial(TYPE, {
  translucent: () => true,
  fabric: {
    type: TYPE,
    uniforms: { color: Color.WHITE, dashLength: 0, dashPattern: 65535 },
    source: /* glsl */ `
      // Declaring this is what makes Cesium pass the line's screen direction (and use dash mode).
      in float v_polylineAngle;

      float dashAt(float x) {
        if (dashLength <= 0.0) return 1.0;
        float bit = floor(fract(x / (dashLength * czm_pixelRatio)) * 16.0);
        return mod(floor(dashPattern / pow(2.0, bit)), 2.0);
      }

      czm_material czm_getMaterial(czm_materialInput materialInput)
      {
        czm_material material = czm_getDefaultMaterial(materialInput);

        // Across the line: 0 at one edge, 1 at the other. Distance from the nearest edge in
        // pixels is how far in we are over how much t changes per pixel, so the outermost
        // pixel gets the fraction of itself the line actually covers.
        float t = materialInput.st.t;
        float perPixel = max(fwidth(t), 1e-5);
        float across = clamp((0.5 - abs(t - 0.5)) / perPixel, 0.0, 1.0);

        // Along the line: the dash mask averaged over a pixel, so its ends are soft too.
        float c = cos(v_polylineAngle);
        float s = sin(v_polylineAngle);
        // Cesium's own dash shader rotates by mat2(c, s, -s, c), which is c*x - s*y.
        float x = c * gl_FragCoord.x - s * gl_FragCoord.y;
        float along = (dashAt(x - 0.5) + dashAt(x) + dashAt(x + 0.5)) / 3.0;

        float a = color.a * across * along;
        if (a < 0.004) discard;
        material.emission = czm_gammaCorrect(color).rgb;
        material.alpha = a;
        return material;
      }
    `,
  },
})

/** Entity-API wrapper for the material above; constant, since a zone is rebuilt when it changes. */
export class ZoneLineMaterialProperty {
  readonly isConstant = true
  readonly definitionChanged = new Event()

  private readonly color: Color
  private readonly dashLength: number
  private readonly dashPattern: number

  constructor(color: Color, dashLength = 0, dashPattern = 65535) {
    this.color = color
    this.dashLength = dashLength
    this.dashPattern = dashPattern
  }

  getType() {
    return TYPE
  }

  getValue(_time?: unknown, result: Record<string, unknown> = {}) {
    result.color = Color.clone(this.color, result.color as Color | undefined)
    result.dashLength = this.dashLength
    result.dashPattern = this.dashPattern
    return result
  }

  equals(other: unknown) {
    return (
      this === other ||
      (other instanceof ZoneLineMaterialProperty &&
        Color.equals(this.color, other.color) &&
        this.dashLength === other.dashLength &&
        this.dashPattern === other.dashPattern)
    )
  }

  /** The type the entity API expects. */
  asProperty() {
    return this as unknown as MaterialProperty
  }
}
