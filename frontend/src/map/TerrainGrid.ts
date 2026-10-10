import { Camera, Cartesian3, Cartesian4, Cartographic, Color, Material, Math as CesiumMath, Matrix4, Transforms } from 'cesium'

const RESNAP_DISTANCE = 300_000 // metres the view may drift from the grid origin before it moves
const SNAP_DEGREES = 2
const FADE_START = 1_500_000 // camera height where the grid starts fading out
const FADE_END = 4_000_000 // ...and is gone (it is a ground grid, not a globe graticule)

// Lines are drawn in a plane tangent to the Earth at a nearby origin, measured from the camera.
// Absolute Earth coordinates in float32 are only good to ~0.5 m and would wobble the lines up close;
// these offsets stay small, so lines are exact at street level.
const SOURCE = /* glsl */ `
uniform vec4 color;
uniform vec3 cameraOffset; // camera position relative to the grid origin
uniform vec3 east;
uniform vec3 north;
uniform float opacity;

const float MIN_CELL_PX = 40.0; // finest cells fade out as they approach a tenth of this
const float LINE_PX = 0.6;      // half line width
const float TIER_ALPHA = 0.16;

// Coverage of the lines every 'cell' metres, anti-aliased in screen space.
float lines(vec2 coord, vec2 metresPerPx, float cell) {
  vec2 px = abs(fract(coord / cell + 0.5) - 0.5) * cell / metresPerPx;
  vec2 line = 1.0 - smoothstep(LINE_PX - 0.5, LINE_PX + 0.5, px);
  return max(line.x, line.y);
}

czm_material czm_getMaterial(czm_materialInput materialInput) {
  czm_material material = czm_getDefaultMaterial(materialInput);
  vec3 offset = cameraOffset + (czm_inverseView * vec4(-materialInput.positionToEyeEC, 0.0)).xyz;
  vec2 coord = vec2(dot(offset, east), dot(offset, north));

  // Three decades of cells. The finest fades out as it gets dense and the coarsest fades in,
  // so stepping to the next decade is seamless and every tenth line reads brighter.
  vec2 metresPerPx = max(fwidth(coord), vec2(1e-4));
  float lod = max(log(max(metresPerPx.x, metresPerPx.y) * MIN_CELL_PX) / log(10.0), 1.0);
  float t = fract(lod);
  float cell = pow(10.0, floor(lod));
  float a = TIER_ALPHA * ((1.0 - t) * lines(coord, metresPerPx, cell)
    + lines(coord, metresPerPx, cell * 10.0)
    + t * lines(coord, metresPerPx, cell * 100.0));

  material.diffuse = color.rgb;
  material.alpha = min(a, 1.0) * opacity;
  return material;
}
`

/** A wireframe grid draped over the terrain, Tron / level-editor style. */
export class TerrainGrid {
  readonly material = new Material({
    fabric: {
      uniforms: {
        color: Color.fromCssColorString('#40c4ff'),
        cameraOffset: new Cartesian3(),
        east: new Cartesian3(),
        north: new Cartesian3(),
        opacity: 1,
      },
      source: SOURCE,
    },
    translucent: false,
  })

  private origin: Cartesian3 | undefined
  private frame = new Matrix4()
  private column = new Cartesian4()

  /** Call before each frame. */
  update(camera: Camera) {
    const u = this.material.uniforms
    const ground = Cartographic.clone(camera.positionCartographic)
    u.opacity = CesiumMath.clamp((FADE_END - ground.height) / (FADE_END - FADE_START), 0, 1)
    ground.height = 0
    const groundPoint = Cartographic.toCartesian(ground)
    if (!this.origin || Cartesian3.distance(groundPoint, this.origin) > RESNAP_DISTANCE) {
      const snap = (rad: number) => CesiumMath.toRadians(Math.round(CesiumMath.toDegrees(rad) / SNAP_DEGREES) * SNAP_DEGREES)
      this.origin = Cartesian3.fromRadians(snap(ground.longitude), snap(ground.latitude))
      Transforms.eastNorthUpToFixedFrame(this.origin, undefined, this.frame)
      Cartesian3.fromCartesian4(Matrix4.getColumn(this.frame, 0, this.column), u.east)
      Cartesian3.fromCartesian4(Matrix4.getColumn(this.frame, 1, this.column), u.north)
    }
    Cartesian3.subtract(camera.positionWC, this.origin, u.cameraOffset)
  }

  destroy() {
    this.material.destroy()
  }
}
