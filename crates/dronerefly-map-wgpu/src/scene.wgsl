// The scene's shaders: the terrain with its imagery, lit models, translucent curtains, lines
// widened on the screen, and the copy of the finished image into the host's frame.
//
// The scene is drawn in linear colors into an sRGB texture; vertex colors come in sRGB.

// Points are drawn from the eye, as globes draw them: `view_proj` has the eye at the origin, and
// `model` takes a draw's vertices there, from where they are measured
struct Uniforms {
    view_proj: mat4x4<f32>,
    model: mat4x4<f32>,
    // Lines: the color over the vertices', with their opacity, when its alpha isn't zero. Terrain: its color
    // without imagery. Linear.
    color: vec4<f32>,
    // The direction to the light, the sun's or the moon's, and whether the terrain has imagery. Lines: their opacity, when
    // it is between 0 and 1
    light: vec4<f32>,
    // The size of the image in pixels, the width of lines in pixels, and pixels per point
    viewport: vec4<f32>,
    // The background, linear, that the land fades into toward the horizon: the sky's horizon
    // where there is one
    fog_color: vec4<f32>,
    // The camera's target from the eye, and the meters from it where the land starts to fade
    // and where it is gone
    fog: vec4<f32>,
    // A line: how high it stands over the ground, from 0 on it to 1 at its heights, in the
    // last value
    tint: vec4<f32>,
    // The terrain: the area of it drawn, in its texture coordinates, west, north, east, south
    clip: vec4<f32>,
    // The terrain: the area of it its texture covers, the same way
    skin: vec4<f32>,
    // The frame of what is drawn, to bend it onto the globe: its place on the world's square,
    // the share of it a meter of the frame is, and 1 if it is bent; 0, already placed
    origin: vec4<f32>,
    // How far the view is on the globe, the sine and cosine of the latitude of its frame, and
    // its frame's place east on the world's square
    globe: vec4<f32>,
    // The eye in the view's frame, and the Earth's radius
    eye: vec4<f32>,
    // The air around the globe: the height of its shell, how much it shows (0 without a
    // sky), the height over which its density falls by a third; and its blue when thin
    air: vec4<f32>,
    air_color: vec4<f32>,
    // A tile of land: its width in meters, how deep its skirts hang and how far out they lean,
    // and meters of its frame for the whole world's square
    tile: vec4<f32>,
    // A tile of land: where its north-west corner is on its elevation tile and its width, in
    // shares of the elevation tile, and the cells of its grid on a side
    dem: vec4<f32>,
    // The light from the sun, linear, and how much the stars show through the air
    sun: vec4<f32>,
    // The light of the sky all around, linear, and how much a draw is lit by day whatever the
    // hour, from 0 to 1: a map in its own colors
    ambient: vec4<f32>,
    // The air's color thick, toward the horizon, linear
    air_pale: vec4<f32>,
    // The thick air's color toward the sun low over the horizon, linear, and how much of it
    // shows
    glow: vec4<f32>,
};

@group(0) @binding(0) var<uniform> u: Uniforms;
@group(1) @binding(0) var image: texture_2d<f32>;
@group(1) @binding(1) var image_sampler: sampler;
// The heights of the elevation tile of a tile of land, in meters
@group(2) @binding(0) var heights: texture_2d<f32>;

fn linear(srgb: vec3<f32>) -> vec3<f32> {
    let low = srgb / 12.92;
    let high = pow((srgb + vec3<f32>(0.055)) / 1.055, vec3<f32>(2.4));
    return select(high, low, srgb <= vec3<f32>(0.04045));
}

// The light on a surface: `around` of the sky's all around, and `direct` of the sun's as much as
// it faces it, `lambert`. By day both are white, and the colors stay as they are. As much as
// `glow`, it is lit as by day whatever the hour, as what shines in its own colors.
fn lit(lambert: f32, around: f32, direct: f32, glow: f32) -> vec3<f32> {
    let scene = u.ambient.rgb * around + u.sun.rgb * (direct * lambert);
    return mix(scene, vec3<f32>(around + direct * lambert), glow);
}

// How much the models are lit as by day whatever the hour: the aircraft and the marks stay
// clear at night
const MODEL_GLOW: f32 = 0.5;

fn gamma(rgb: vec3<f32>) -> vec3<f32> {
    let low = rgb * 12.92;
    let high = 1.055 * pow(rgb, vec3<f32>(1.0 / 2.4)) - vec3<f32>(0.055);
    return select(high, low, rgb <= vec3<f32>(0.0031308));
}

// Where a vertex of a draw is, from the eye: its frame's place and scale in `model`. The one
// place a vertex is projected: Web Mercator in meters at the camera's scale today; a globe
// would turn it onto its sphere here.
fn place(at: vec3<f32>) -> vec4<f32> {
    var position = at;
    if (u.origin.w < 0.5) {
        return u.model * vec4<f32>(position, 1.0);
    }
    // Past the world's square, the caps over the poles: on the globe only, out from the edge
    // of the square as the view turns into it, from half way
    var y = u.origin.y - position.y * u.origin.z;
    if (y < 0.0 || y > 1.0) {
        let edge = clamp(y, 0.0, 1.0);
        y = edge + (y - edge) * smoothstep(0.5, 1.0, u.globe.x);
        position.y = (u.origin.y - y) / u.origin.z;
    }
    let flat = u.model * vec4<f32>(position, 1.0);
    if (u.globe.x <= 0.0) {
        return flat;
    }
    // On the globe: the vertex on the world's square, then on the sphere in the
    // frame of the view, east, north and up from its place, the Earth's center under it. Its
    // latitude from `exp` alone, as `atan` and `sin` are off by hundreds of meters on some GPUs.
    let pi = 3.14159265;
    let x = u.origin.x + position.x * u.origin.z;
    let t = exp(pi - y * 2.0 * pi);
    let sin_lat = (t * t - 1.0) / (t * t + 1.0);
    let cos_lat = 2.0 * t / (t * t + 1.0);
    let dl = (x - u.globe.w) * 2.0 * pi;
    let sin0 = u.globe.y;
    let cos0 = u.globe.z;
    let east = cos_lat * sin(dl);
    let north = cos0 * sin_lat - sin0 * cos_lat * cos(dl);
    let up = cos0 * cos_lat * cos(dl) + sin0 * sin_lat;
    let radius = u.eye.w;
    let sphere = vec3<f32>(east, north, up) * (radius + position.z);
    // The far side of the globe, once it is mostly the globe: on the eye, where nothing is drawn
    let from_center = u.eye.xyz + vec3<f32>(0.0, 0.0, radius);
    if (u.globe.x > 0.5
        && dot(normalize(sphere), normalize(from_center)) < radius / length(from_center) - 1e-5) {
        return vec4<f32>(0.0, 0.0, 0.0, 1.0);
    }
    let bent = vec3<f32>(sphere.xy, (up - 1.0) * radius + up * position.z) - u.eye.xyz;
    return vec4<f32>(mix(flat.xyz, bent, u.globe.x), 1.0);
}

// A color faded into the background by its distance from the camera's target: the land ends
// in the sky at the horizon, its edge unseen
fn fogged(rgb: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    let far = smoothstep(u.fog.z, u.fog.w, distance(world.xy, u.fog.xy));
    if (u.air.y <= 0.0) {
        return mix(rgb, u.fog_color.rgb, far);
    }
    // With the air, the land fades into the sky right behind it: each of them only where it
    // shows, as both go through the air step by step
    if (far <= 0.0) {
        return hazed(rgb, world);
    }
    if (far >= 1.0) {
        return air_sky(normalize(world));
    }
    return mix(hazed(rgb, world), air_sky(normalize(world)), far);
}

// The air around the globe: a shell over the sphere, `air.x` meters high, its density falling
// by a third every `air.z` meters. Along a way from the eye, the air it goes through, in
// meters at the land's density: little straight down, much aslant, most grazing the sphere,
// none past it into space. Its light, against black space, shows by `AIR_SKY` meters of it;
// over the land, the land fades by `AIR_LAND`, so that the land near keeps its colors; thin,
// the air is `air_color`'s deep blue, thick, `air_pale`, toward the horizon, and `glow` toward
// the sun low over it.
const AIR_SKY: f32 = 4000.0;
const AIR_LAND: f32 = 60000.0;
const AIR_THICK: f32 = 150000.0;
const AIR_STEPS: i32 = 24;
// The longest step, in meters: the air's density changes little over it, so that a way to the
// land near the eye takes one or two steps, and only the long ways of the sky take them all
const AIR_STEP: f32 = 2500.0;
const AIR_SPACE: f32 = 1500000.0;

// The meters of air at the land's density along `way` from the eye, up to `far`
fn air_through(way: vec3<f32>, far: f32) -> f32 {
    let radius = u.eye.w;
    let top = radius + u.air.x;
    let from_center = u.eye.xyz + vec3<f32>(0.0, 0.0, radius);
    // The point of the way nearest the center, there the shell's chord is the most precise
    let middle = -dot(from_center, way);
    let lowest = length(from_center + way * middle);
    if (lowest >= top) {
        return 0.0;
    }
    let half = sqrt((top - lowest) * (top + lowest));
    // Not stopped by the sphere: the land drawn is flat near the eye, and under the horizon
    // the sky is that of air at the land's density, as pale as at the horizon
    let end = min(middle + half, far);
    let start = max(middle - half, 0.0);
    if (end <= start) {
        return 0.0;
    }
    let steps = clamp(i32(ceil((end - start) / AIR_STEP)), 1, AIR_STEPS);
    let step = (end - start) / f32(steps);
    var sum = 0.0;
    for (var i = 0; i < steps; i++) {
        let at = from_center + way * (start + (f32(i) + 0.5) * step);
        sum += exp(-max(length(at) - radius, 0.0) / u.air.z);
    }
    return sum * step;
}

// The air's color through that much of it along `way`: pale thick, near the land, and in the
// glow's colors toward the sun low over the horizon; from space, blue even grazing the globe,
// its edge no white ring, paler only half as much `AIR_SPACE` up
fn air_tint(through: f32, way: vec3<f32>) -> vec3<f32> {
    let height = length(u.eye.xyz + vec3<f32>(0.0, 0.0, u.eye.w)) - u.eye.w;
    let pale = (1.0 - exp(-through / AIR_THICK)) * AIR_SPACE / (AIR_SPACE + max(height, 0.0));
    var thick = u.air_pale.rgb;
    let lengths = length(way.xy) * length(u.light.xy);
    if (u.glow.a > 0.0 && lengths > 1e-4) {
        // All around the horizon a little, most toward the sun
        let toward = dot(way.xy, u.light.xy) / lengths * 0.5 + 0.5;
        thick = mix(thick, u.glow.rgb, u.glow.a * (0.2 + 0.8 * toward * toward * toward));
    }
    return mix(u.air_color.rgb, thick, pale);
}

// The sky along a way: the light of the air it goes through, against black space
fn air_sky(way: vec3<f32>) -> vec3<f32> {
    let through = air_through(way, 1e12);
    return air_tint(through, way) * (1.0 - exp(-through / AIR_SKY));
}

// The land seen through the air between it and the eye
fn hazed(rgb: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    let strength = u.air.y;
    if (strength <= 0.0) {
        return rgb;
    }
    // On the globe, a cell of a coarse tile is flat: its middle dips under the sphere, by
    // kilometers for the tiles of the first zooms, drawn while the sharper ones come, and seen
    // through so much more air its cells would show as a grid. Under the sphere, the point of
    // the land as high as the sphere instead.
    let from_center = u.eye.xyz + vec3<f32>(0.0, 0.0, u.eye.w);
    let at = from_center + world;
    let lifted = at * max(u.eye.w / length(at), 1.0) - from_center;
    let seen = mix(world, lifted, clamp(u.globe.x, 0.0, 1.0));
    let far = length(seen);
    let through = air_through(seen / far, far);
    let haze = strength * (1.0 - exp(-through / AIR_LAND));
    return mix(rgb, air_tint(through, seen / far), haze);
}

// The shadows the buildings cast

struct Cast {
    // From the eye to the two depths seen from the light, the sharp one then the coarse one
    // around it: -1 to 1 across them, 0 to 1 away from the light
    sharp: mat4x4<f32>,
    coarse: mat4x4<f32>,
    // The way to the light, and how much the shadows show
    toward: vec4<f32>,
    // The meters of a pixel of each, and the share of the texture's width and height of one
    pixel: vec4<f32>,
};

@group(3) @binding(0) var<uniform> shadows: Cast;
@group(3) @binding(1) var depths: texture_depth_2d;
@group(3) @binding(2) var depths_sampler: sampler_comparison;
// The one a building is drawn into
@group(1) @binding(0) var<uniform> caster: mat4x4<f32>;

// The share of the light the ground, a roof and a wall lose in a shadow, linear. A wall facing
// the light, once in the shadow, is about as dark as one facing away. Imagery has shadows of its
// own: those there are lighter.
const CAST_GROUND: f32 = 0.46;
const CAST_IMAGERY: f32 = 0.38;
const CAST_ROOF: f32 = 0.38;
const CAST_WALL: f32 = 0.3;

// How much of the light one of the depths leaves at a point of it, over the five pixels around it
// each way, less for the farther ones, so that the edge of a shadow is soft and without steps:
// nine reads, each between four pixels at the place that gives them their shares. `left` is where
// the depth starts across the texture.
fn light_at(at: vec3<f32>, left: f32) -> f32 {
    let uv = vec2<f32>((at.x * 0.5 + 0.5) * 0.5 + left, 0.5 - at.y * 0.5);
    let pixels = uv / shadows.pixel.zw;
    let corner = floor(pixels + 0.5);
    let s = pixels + 0.5 - corner;
    let shares = array<vec2<f32>, 3>(4.0 - 3.0 * s, vec2<f32>(7.0), 1.0 + 3.0 * s);
    let places = array<vec2<f32>, 3>(
        (3.0 - 2.0 * s) / shares[0] - 2.0,
        (3.0 + s) / shares[1],
        s / shares[2] + 2.0,
    );
    var light = 0.0;
    for (var y = 0; y < 3; y++) {
        for (var x = 0; x < 3; x++) {
            let place = corner - 0.5 + vec2<f32>(places[x].x, places[y].y);
            light += shares[x].x * shares[y].y
                * textureSampleCompareLevel(depths, depths_sampler, place * shadows.pixel.zw, at.z);
        }
    }
    return light / 144.0;
}

// How much a point from the eye is in a shadow, from 0 to 1, on a surface that faces `normal`:
// read a little off it, by as many pixels of the depths as are read around it, so that it
// doesn't shade itself even under a low light
fn shadowed(world: vec3<f32>, normal: vec3<f32>) -> f32 {
    if (shadows.toward.w <= 0.0) {
        return 0.0;
    }
    let sharp = (shadows.sharp * vec4<f32>(world + normal * shadows.pixel.x * 3.2, 1.0)).xyz;
    let from_middle = max(abs(sharp.x), abs(sharp.y));
    // From one to the other over the last of the sharp one, and to none at the coarse one's edge
    let to_coarse = smoothstep(0.85, 0.97, from_middle);
    var light = 0.0;
    if (to_coarse < 1.0) {
        light += light_at(sharp, 0.0) * (1.0 - to_coarse);
    }
    if (to_coarse > 0.0) {
        let coarse = (shadows.coarse * vec4<f32>(world + normal * shadows.pixel.y * 3.2, 1.0)).xyz;
        let ends = smoothstep(0.85, 0.97, max(abs(coarse.x), abs(coarse.y)));
        if (ends < 1.0) {
            light += mix(light_at(coarse, 0.5), 1.0, ends) * to_coarse;
        } else {
            light += to_coarse;
        }
    }
    return (1.0 - light) * shadows.toward.w;
}

// A building in the depths
@vertex
fn vs_caster(
    @location(0) position: vec3<f32>,
    @location(3) floor: f32,
) -> @builtin(position) vec4<f32> {
    let risen = vec3<f32>(position.xy, floor + (position.z - floor) * u.light.w);
    return caster * place(risen);
}

// Terrain

struct TerrainOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) world: vec3<f32>,
};

// The height of the land at a point of its tile, 0 to 1 from its north-west corner, between the
// pixels of its elevation tile, pixel centers at halves, as `Dem::height_at_world` reads them;
// past the elevation tile, at its edge
fn ground(uv: vec2<f32>) -> f32 {
    let size = vec2<i32>(textureDimensions(heights));
    let last = size - vec2<i32>(1);
    let pixel = clamp(
        (u.dem.xy + uv * u.dem.z) * vec2<f32>(size) - 0.5,
        vec2<f32>(0.0),
        vec2<f32>(last),
    );
    let c = vec2<i32>(floor(pixel));
    let f = pixel - floor(pixel);
    let d = min(c + vec2<i32>(1), last);
    let top = mix(textureLoad(heights, c, 0).r, textureLoad(heights, vec2<i32>(d.x, c.y), 0).r, f.x);
    let bottom = mix(textureLoad(heights, vec2<i32>(c.x, d.y), 0).r, textureLoad(heights, d, 0).r, f.x);
    return mix(top, bottom, f.y);
}

// A point of the grid of the tiles: on the heights of the tile drawn, in meters
// east and north of its middle; a skirt hangs under its edge and leans out of it, a cap over a
// pole goes on past the world's square
@vertex
fn vs_terrain(@location(0) grid: vec4<f32>) -> TerrainOut {
    let uv = grid.xy;
    let width = u.tile.x;
    // Its slope from the heights a cell away on each side
    let step = 1.0 / u.dem.w;
    let cell = width * step;
    let east = ground(uv + vec2<f32>(step, 0.0)) - ground(uv - vec2<f32>(step, 0.0));
    let north = ground(uv - vec2<f32>(0.0, step)) - ground(uv + vec2<f32>(0.0, step));
    let normal = normalize(cross(vec3<f32>(2.0 * cell, 0.0, east), vec3<f32>(0.0, 2.0 * cell, north)));
    var position = vec3<f32>(
        (uv.x - 0.5) * width,
        (0.5 - uv.y) * width + grid.w * u.tile.w,
        ground(uv),
    );
    if (grid.z > 0.5) {
        let side = select(vec2<f32>(0.0), vec2<f32>(-1.0), uv <= vec2<f32>(0.0))
            + select(vec2<f32>(0.0), vec2<f32>(1.0), uv >= vec2<f32>(1.0));
        position += vec3<f32>(side.x * u.tile.z, -side.y * u.tile.z, -u.tile.y);
    }
    var out: TerrainOut;
    let world = place(position);
    out.clip = u.view_proj * world;
    out.normal = normal;
    out.uv = uv;
    out.world = world.xyz;
    return out;
}

// The texture of a tile of land at a point of it
fn skin(in: TerrainOut) -> vec3<f32> {
    let st = (in.uv - u.skin.xy) / (u.skin.zw - u.skin.xy);
    return textureSample(image, image_sampler, st).rgb;
}

// The land in its texture's color, lit by the hour and seen through the air
fn land(in: TerrainOut, sampled: vec3<f32>) -> vec4<f32> {
    let base = mix(u.color.rgb, sampled, u.light.w);
    // Imagery has its own shadows: a light touch of shading shows the relief on it
    let lambert = max(dot(normalize(in.normal), u.light.xyz), 0.0);
    let glow = u.ambient.w;
    let shade = mix(lit(lambert, 0.45, 0.55, glow), lit(lambert, 0.8, 0.3, glow), u.light.w);
    let cast_share = mix(CAST_GROUND, CAST_IMAGERY, u.light.w);
    let left = 1.0 - cast_share * shadowed(in.world, normalize(in.normal));
    return vec4<f32>(fogged(base * shade * left, in.world), 1.0);
}

// A tile of land with its texture, all of it: no pixel of it is left out, which lets the GPU
// shade only those nothing hides
@fragment
fn fs_terrain_whole(in: TerrainOut) -> @location(0) vec4<f32> {
    return land(in, skin(in));
}

// A tile of land with its texture, over the area of it drawn: out of it, another tile is
@fragment
fn fs_terrain(in: TerrainOut) -> @location(0) vec4<f32> {
    // Sampled before leaving, in uniform control flow for its mipmaps
    let sampled = skin(in);
    // A pixel past its edge: the next part starts there, and no crack shows between them
    let pad = fwidth(in.uv);
    if (any(in.uv < u.clip.xy - pad) || any(in.uv > u.clip.zw + pad)) {
        discard;
    }
    return land(in, sampled);
}

// Models and curtains

struct SolidOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) world: vec3<f32>,
};

@vertex
fn vs_solid(
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
) -> SolidOut {
    var out: SolidOut;
    let world = place(position);
    out.clip = u.view_proj * world;
    out.world = world.xyz;
    out.normal = (u.model * vec4<f32>(normal, 0.0)).xyz;
    out.color = vec4<f32>(linear(color.rgb), color.a);
    return out;
}

// The models that are one among many of their mesh, one instance each, unlit: where the mesh
// of each is from the eye, in its four columns, and its opacity; the uniforms give the
// projection only
@vertex
fn vs_instance(
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) model_x: vec4<f32>,
    @location(4) model_y: vec4<f32>,
    @location(5) model_z: vec4<f32>,
    @location(6) model_w: vec4<f32>,
    @location(7) opacity: f32,
) -> SolidOut {
    let model = mat4x4<f32>(model_x, model_y, model_z, model_w);
    let world = model * vec4<f32>(position, 1.0);
    var out: SolidOut;
    out.clip = u.view_proj * world;
    out.world = world.xyz;
    out.normal = vec3<f32>(0.0);
    out.color = vec4<f32>(linear(color.rgb), color.a * opacity);
    return out;
}

// The curtain under a line, sunk onto the ground with it by the light's last value: 0 flat on
// it, 1 up to its heights
@vertex
fn vs_curtain(
    @location(0) position: vec3<f32>,
    @location(1) color: vec4<f32>,
    @location(2) floor: f32,
) -> SolidOut {
    let risen = vec3<f32>(position.xy, floor + (position.z - floor) * u.light.w);
    var out: SolidOut;
    let world = place(risen);
    out.clip = u.view_proj * world;
    out.world = world.xyz;
    out.normal = vec3<f32>(0.0);
    out.color = vec4<f32>(linear(color.rgb), color.a);
    return out;
}

@fragment
fn fs_solid(in: SolidOut) -> @location(0) vec4<f32> {
    var rgb = in.color.rgb;
    if (dot(in.normal, in.normal) > 0.0) {
        let lambert = max(dot(normalize(in.normal), u.light.xyz), 0.0);
        rgb = rgb * lit(lambert, 0.5, 0.6, MODEL_GLOW);
    }
    rgb = fogged(rgb, in.world);
    // Premultiplied, as the hosts blend
    return vec4<f32>(rgb * in.color.a, in.color.a);
}

// A white shape in the uniform color, linear, its opacity the vertices' times the color's:
// unlit, as a mark on the scene
@fragment
fn fs_tint(in: SolidOut) -> @location(0) vec4<f32> {
    let alpha = in.color.a * u.color.a;
    return vec4<f32>(u.color.rgb * alpha, alpha);
}

// The curtain under a line, faint by the color's last value: gone seen from the top
@fragment
fn fs_curtain(in: SolidOut) -> @location(0) vec4<f32> {
    let alpha = in.color.a * u.color.a;
    return vec4<f32>(fogged(in.color.rgb, in.world) * alpha, alpha);
}

// A model as a ghost, what is only guessed, or on its way out of sight: lit as a model, paler
// by the color's last value, and faint by the light's
@fragment
fn fs_ghost(in: SolidOut) -> @location(0) vec4<f32> {
    var rgb = in.color.rgb;
    if (dot(in.normal, in.normal) > 0.0) {
        let lambert = max(dot(normalize(in.normal), u.light.xyz), 0.0);
        rgb = rgb * lit(lambert, 0.5, 0.6, MODEL_GLOW);
    }
    rgb = mix(rgb, vec3<f32>(dot(rgb, vec3<f32>(0.2126, 0.7152, 0.0722))), u.color.a);
    let alpha = in.color.a * u.light.w;
    return vec4<f32>(rgb * alpha, alpha);
}

// Buildings

struct BuildingOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) normal: vec3<f32>,
    @location(1) color: vec3<f32>,
    @location(2) world: vec3<f32>,
    // On a wall: the meters along it and up from the ground
    @location(3) on: vec2<f32>,
    // The wall's length and height, no length for a roof, and its building's own number
    @location(4) @interpolate(flat, either) wall: vec3<f32>,
};

// Rising from the ground they stand on, by the light's last value: 0 flat on it, 1 at their
// heights
@vertex
fn vs_building(
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) color: vec4<f32>,
    @location(3) floor: f32,
    @location(4) wall: vec4<f32>,
) -> BuildingOut {
    let up = position.z - floor;
    var out: BuildingOut;
    let world = place(vec3<f32>(position.xy, floor + up * u.light.w));
    out.clip = u.view_proj * world;
    out.world = world.xyz;
    out.normal = normal;
    out.color = linear(color.rgb);
    out.on = vec2<f32>(wall.x, up);
    out.wall = wall.yzw;
    return out;
}

// The meters of a storey and from a window to the next, about: a wall has a whole number of each
const STOREY: f32 = 3.1;
const BAY: f32 = 2.9;
// The lowest and the shortest wall with windows
const WINDOWS_FROM: vec2<f32> = vec2<f32>(2.0, 2.4);
// Half of a window, in shares of a bay and of a storey
const WINDOW: vec2<f32> = vec2<f32>(0.19, 0.27);
// The shade of a window by day, and its light at night, linear
const GLASS: vec3<f32> = vec3<f32>(0.48, 0.52, 0.58);
const LAMP: vec3<f32> = vec3<f32>(0.95, 0.62, 0.28);
// The share of the windows lit at night
const LAMPS: f32 = 0.28;

// A number from 0 to 1 out of three
fn scattered(at: vec3<f32>) -> f32 {
    var p = fract(at * vec3<f32>(0.1031, 0.1030, 0.0973));
    p += dot(p, p.yzx + 33.33);
    return fract((p.x + p.y) * p.z);
}

// How much of a pixel a band covers, `reach` to each side of zero, by the pixel's width
fn covered(at: f32, reach: f32, pixel: f32) -> f32 {
    let start = max(at - pixel * 0.5, -reach);
    let end = min(at + pixel * 0.5, reach);
    return clamp((end - start) / pixel, 0.0, 1.0);
}

// `light.xy` is the direction to the sun, or to a light that turns with the view where it is
// straight up; `light.z` how much of the night it is, for the lamps; all of them in the light of
// the hour. Roofs in their full color; walls a little darker, from three quarters of the color
// away from the light to nearly all of it facing it, with a little of a fill light turned 100 degrees from
// it, so that two walls the light sees alike still differ. Windows on them where `skin.w` is 1.
@fragment
fn fs_building(in: BuildingOut) -> @location(0) vec4<f32> {
    let size = max(in.wall.xy, vec2<f32>(0.1));
    let cells = max(round(size / vec2<f32>(BAY, STOREY)), vec2<f32>(1.0));
    let at = in.on / size * cells;
    // Read before any branch, where the pixels around must all go the same way
    let pixel = max(fwidth(at), vec2<f32>(1e-4));

    // On a map, in the color of its buildings: the uniform's, by its alpha
    var rgb = mix(in.color, u.color.rgb, u.color.a);
    var lamps = vec3<f32>(0.0);
    if (in.wall.x > 0.0) {
        let n = normalize(in.normal);
        let key = normalize(u.light.xy);
        let turn = 1.7453293;
        let fill = vec2<f32>(
            cos(turn) * key.x - sin(turn) * key.y,
            sin(turn) * key.x + cos(turn) * key.y,
        );
        let half_fill = dot(n.xy, fill) * 0.5 + 0.5;
        var shade = 0.73 + 0.15 * max(dot(n.xy, key), 0.0) + 0.08 * half_fill;
        // Darker at its foot, where the ground takes some of the sky's light, over a third of a
        // low wall and a few meters of a high one, and a touch darker down the whole of it, as
        // in the depth of a street
        let up = max(in.on.y, 0.0);
        shade *= mix(0.8, 1.0, smoothstep(0.0, clamp(size.y * 0.35, 1.0, 4.0), up));
        shade *= mix(0.92, 1.0, clamp(up / size.y, 0.0, 1.0));
        // The shade applies to the color as seen: in linear light it would look much flatter.
        // Each building's walls a little warmer or cooler than the next's.
        let tint = mix(vec3<f32>(1.05, 1.0, 0.91), vec3<f32>(0.93, 0.98, 1.06), in.wall.z);
        rgb *= tint * pow(shade, 2.2);

        if (u.skin.w > 0.0 && all(size >= WINDOWS_FROM)) {
            let cell = clamp(floor(at), vec2<f32>(0.0), cells - 1.0);
            let from_middle = at - cell - 0.5;
            let sharp = covered(from_middle.x, WINDOW.x, pixel.x)
                * covered(from_middle.y, WINDOW.y, pixel.y);
            // Too small on the screen, they fade into the mean of the wall, so that it neither
            // flickers nor changes its shade
            let far = smoothstep(0.12, 0.4, max(pixel.x, pixel.y));
            let mean = 4.0 * WINDOW.x * WINDOW.y;
            let window = mix(sharp, mean, far);
            rgb *= mix(vec3<f32>(1.0), GLASS, window);
            // At night, some of them lit, each as bright as its own number; few at dusk
            let share = LAMPS * sqrt(u.light.z);
            let own = scattered(vec3<f32>(cell, in.wall.z * 4096.0 + size.x));
            let lamp = select(0.0, 0.5 + 0.5 * own / max(share, 1e-3), own < share);
            // Dimmer once faded: spread over a wall, their light would show as a brown one
            lamps = LAMP * window * mix(lamp, share * 0.3, far);
        }
        // Only what faces the light has any to lose
        let facing = smoothstep(0.0, 0.25, dot(n, shadows.toward.xyz));
        if (facing > 0.0) {
            rgb *= 1.0 - CAST_WALL * facing * shadowed(in.world, n);
        }
    } else {
        rgb *= 1.0 - CAST_ROOF * shadowed(in.world, vec3<f32>(0.0, 0.0, 1.0));
    }
    let seen = rgb * lit(1.0, 0.6, 0.4, u.ambient.w) + lamps;
    return vec4<f32>(fogged(seen, in.world), 1.0);
}

// The trees
//
// Of their set's uniforms: `clip`, the meters from the camera's target from which they get
// smaller and where none is left, from which those of the woods are fewer, and their size;
// `skin`, the way to the light; `tile`, the color of their crowns, its last value 1 where theirs
// of the imagery goes before it.

const FEWEST: f32 = 0.35;
const SOWN: f32 = 0.1;
// The color of needles, in shares of the common one
const NEEDLES: vec3<f32> = vec3<f32>(0.42, 0.6, 0.62);
const TRUNK: vec3<f32> = vec3<f32>(0.17, 0.115, 0.075);
const CAST_TREE: f32 = 0.34;

struct TreeOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    @location(1) normal: vec3<f32>,
    // The share of its height, 1 on the trunk, and 1 for a conifer
    @location(2) on: vec3<f32>,
    @location(3) @interpolate(flat, either) own: f32,
    // Linear, its last value the share of it over the common color
    @location(4) @interpolate(flat, either) color: vec4<f32>,
};

// A conifer's crown, from the round one's directions: a cone of radius 1 from its foot, flat under
// it, to its top
const CONE_FOOT: f32 = 0.12;
const CONE_EDGE: f32 = -0.4;

// A point of the shape of a tree: the round one's, or a conifer's
fn shaped(position: vec3<f32>, normal: vec3<f32>, trunk: f32, needles: f32) -> vec3<f32> {
    if (needles < 0.5 || trunk > 0.5) {
        return position;
    }
    let wide = length(normal.xy);
    let up = clamp((normal.z - CONE_EDGE) / (1.0 - CONE_EDGE), 0.0, 1.0);
    let radius = select(1.0 - up, wide / sqrt(1.0 - CONE_EDGE * CONE_EDGE), normal.z < CONE_EDGE);
    return vec3<f32>(normal.xy / max(wide, 1e-4) * radius, mix(CONE_FOOT, 1.0, up));
}

// A point of a tree in its set's frame; `size` is its height, its crown's radius, its own number
// and its rank
fn grown(position: vec3<f32>, foot: vec3<f32>, size: vec4<f32>, needles: f32) -> vec3<f32> {
    let away = length(place(foot).xy - u.fog.xy);
    // The first to go from the woods are those of the highest ranks, each getting smaller
    let left = mix(1.0, FEWEST, smoothstep(u.clip.z, max(u.clip.y, u.clip.z + 1.0), away));
    let kept = smoothstep(0.0, 0.08, mix(SOWN, 1.0, left) + 0.08 - size.w);
    let k = kept * (1.0 - smoothstep(u.clip.x, u.clip.y, away)) * u.clip.w * u.light.w;
    let turn = size.z * 6.2831853;
    let c = cos(turn);
    let s = sin(turn);
    let level = vec2<f32>(c * position.x - s * position.y, s * position.x + c * position.y);
    // The tall and narrow ones, those of the woods, thinner to their top
    let slim = smoothstep(2.8, 4.5, size.x / size.y) * (1.0 - needles);
    let wide = size.y * (1.0 - 0.45 * slim * max(position.z - 0.45, 0.0));
    return foot + vec3<f32>(level * wide, position.z * size.x) * k;
}

@vertex
fn vs_tree(
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) trunk: f32,
    @location(3) foot: vec3<f32>,
    @location(4) size: vec4<f32>,
    @location(5) color: vec4<f32>,
    @location(6) needles: f32,
) -> TreeOut {
    var out: TreeOut;
    let point = shaped(position, normal, trunk, needles);
    let world = place(grown(point, foot, size, needles));
    out.clip = u.view_proj * world;
    out.world = world.xyz;
    let c = cos(size.z * 6.2831853);
    let s = sin(size.z * 6.2831853);
    var n = normal;
    if (needles > 0.5 && trunk < 0.5 && n.z >= CONE_EDGE) {
        // Out of the side of the cone, and up at its top
        n = normalize(vec3<f32>(n.xy / max(length(n.xy), 0.05) * size.x, size.y));
    }
    out.normal = vec3<f32>(c * n.x - s * n.y, s * n.x + c * n.y, n.z);
    out.on = vec3<f32>(point.z, trunk, needles);
    out.own = size.z;
    out.color = vec4<f32>(linear(color.rgb), color.a * u.tile.w);
    return out;
}

// A tree in the depths
@vertex
fn vs_tree_caster(
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) trunk: f32,
    @location(3) foot: vec3<f32>,
    @location(4) size: vec4<f32>,
    @location(6) needles: f32,
) -> @builtin(position) vec4<f32> {
    let point = shaped(position, normal, trunk, needles);
    return caster * place(grown(point, foot, size, needles));
}

@fragment
fn fs_tree(in: TreeOut) -> @location(0) vec4<f32> {
    let n = normalize(in.normal);
    // The tiers of a conifer's branches, too small to see from afar
    let tiers = in.on.x * 7.0 + 0.6 * in.own;
    let clear = 1.0 - smoothstep(0.15, 0.5, fwidth(tiers));
    // Each a little lighter or darker, yellower or bluer than the next
    let tint = mix(vec3<f32>(1.1, 1.02, 0.82), vec3<f32>(0.86, 0.97, 1.02), in.own);
    let light = 0.88 + 0.24 * fract(in.own * 7.13);
    // Those of the imagery differ on their own
    let usual = u.tile.rgb * mix(vec3<f32>(1.0), NEEDLES, in.on.z);
    let crown = mix(usual * tint * light, in.color.rgb, in.color.a);
    let rgb = mix(crown, TRUNK, in.on.y);
    // Soft, as light goes through leaves: around to the side away from the sun, and darker low,
    // under the rest of the crown
    let facing = dot(n, u.skin.xyz);
    var shade = 0.68 + 0.36 * smoothstep(-0.7, 1.0, facing);
    shade *= mix(0.8, 1.0, smoothstep(0.2, 0.8, in.on.x));
    // Each tier darker at its top, under the one over it
    shade *= 1.0 - 0.22 * in.on.z * (1.0 - in.on.y) * mix(0.5, smoothstep(0.35, 1.0, fract(tiers)), clear);
    var seen = rgb * pow(shade, 2.2) * lit(1.0, 0.6, 0.4, u.ambient.w);
    let faces = smoothstep(0.0, 0.4, facing);
    if (faces > 0.0) {
        seen *= 1.0 - CAST_TREE * faces * shadowed(in.world, n);
    }
    return vec4<f32>(fogged(seen, in.world), 1.0);
}

// The shade of the buildings on the ground

struct ShadeOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) world: vec3<f32>,
    // 1 at the foot of the wall, 0 where the shade ends
    @location(1) near: f32,
};

// The share of its distance to the eye the shade comes nearer by, so that the land's mesh,
// coarser than its heights under the shade, doesn't cover it in places
const SHADE_PULL: f32 = 0.03;
// The share of the light the ground loses at the foot of a wall, linear
const SHADE: f32 = 0.55;

@vertex
fn vs_shade(@location(0) position: vec3<f32>, @location(1) near: f32) -> ShadeOut {
    var out: ShadeOut;
    let world = place(position);
    out.clip = u.view_proj * vec4<f32>(world.xyz * (1.0 - SHADE_PULL), world.w);
    out.world = world.xyz;
    out.near = near;
    return out;
}

// The light the shade leaves, in the alpha: it comes as the buildings rise, by the light's last
// value, and goes in the fog with the land
@fragment
fn fs_shade(in: ShadeOut) -> @location(0) vec4<f32> {
    let near = clamp(in.near, 0.0, 1.0);
    let far = smoothstep(u.fog.z, u.fog.w, distance(in.world.xy, u.fog.xy));
    return vec4<f32>(0.0, 0.0, 0.0, 1.0 - SHADE * near * near * u.light.w * (1.0 - far));
}

// Its alpha is all it gives: the blending darkens the land by the one there, then sets this one
@fragment
fn fs_shaded(in: SkyOut) -> @location(0) vec4<f32> {
    return vec4<f32>(0.0, 0.0, 0.0, 1.0);
}

// Lines widened on the screen

struct LineOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) color: vec4<f32>,
    // Pixels from the segment's start on the screen, for the dashes, below zero solid: times the
    // clip's w, and its w, so that their ratio is the same across the screen as it would be
    // without perspective, which WebGL can't interpolate
    @location(1) along: f32,
    @location(2) w: f32,
};

// The share of its distance to the eye a line sunk on the land comes nearer by
const SUNK_PULL: f32 = 0.1;

// Moves a point behind the camera's near plane along its segment, onto the plane
fn clip_to_near(p: vec4<f32>, q: vec4<f32>) -> vec4<f32> {
    let near = 1e-4;
    if (p.w >= near) {
        return p;
    }
    let t = (near - p.w) / (q.w - p.w);
    return mix(p, q, t);
}

@vertex
fn vs_line(
    @location(0) a: vec3<f32>,
    @location(1) b: vec3<f32>,
    @location(2) corner: vec2<f32>,
    @location(3) color: vec4<f32>,
    @location(4) dashed: f32,
    @location(5) floor: vec2<f32>,
) -> LineOut {
    var out: LineOut;
    out.along = -1.0;
    // The line: as high over the ground under each end as `tint.w`, 1 at its height
    let at_a = vec3<f32>(a.xy, floor.x + (a.z - floor.x) * u.tint.w);
    let at_b = vec3<f32>(b.xy, floor.y + (b.z - floor.y) * u.tint.w);
    // Sunk, on the land: pulled toward the eye along the way it looks at them, where they stay
    // on the screen, so that the land's mesh, coarser than its heights under the line, doesn't
    // cover it in places
    let pull = 1.0 - SUNK_PULL * (1.0 - u.tint.w);
    let wa = place(at_a);
    let wb = place(at_b);
    var ca = u.view_proj * vec4<f32>(wa.xyz * pull, wa.w);
    var cb = u.view_proj * vec4<f32>(wb.xyz * pull, wb.w);
    if (ca.w < 1e-4 && cb.w < 1e-4) {
        out.clip = vec4<f32>(2.0, 2.0, 2.0, 1.0);
        out.color = vec4<f32>(0.0);
        out.w = 1.0;
        return out;
    }
    let pa = clip_to_near(ca, cb);
    let pb = clip_to_near(cb, ca);
    let size = u.viewport.xy;
    let sa = pa.xy / pa.w * size * 0.5;
    let sb = pb.xy / pb.w * size * 0.5;
    if (dashed > 0.5) {
        out.along = corner.x * length(sb - sa);
    }
    var along = sb - sa;
    if (dot(along, along) < 1e-8) {
        along = vec2<f32>(1.0, 0.0);
    }
    along = normalize(along);
    let side = vec2<f32>(-along.y, along.x);
    let half_width = u.viewport.z * 0.5;
    // Past each end by half the width, so that segments overlap at their joints
    let offset = side * corner.y * half_width + along * (corner.x * 2.0 - 1.0) * half_width;
    var p = select(pa, pb, corner.x > 0.5);
    p = vec4<f32>(p.xy + offset / (size * 0.5) * p.w, p.z, p.w);
    out.clip = p;
    out.along = out.along * p.w;
    out.w = p.w;
    if (u.color.a > 0.0) {
        // The casing, as transparent as the line over it
        out.color = vec4<f32>(u.color.rgb, u.color.a * color.a);
    } else {
        out.color = vec4<f32>(linear(color.rgb), color.a);
    }
    // Lines take their opacity from the light's last value, below one: a line where it is
    // hidden
    if (u.light.w > 0.0 && u.light.w < 1.0) {
        out.color.a = out.color.a * u.light.w;
    }
    return out;
}

// A segment without dashes, and not wholly clear: no pixel of it is left out. Thousands of them
// overlap along the line, and the GPU draws them much faster knowing it.
@fragment
fn fs_line_solid(in: LineOut) -> @location(0) vec4<f32> {
    return vec4<f32>(in.color.rgb * in.color.a, in.color.a);
}

@fragment
fn fs_line(in: LineOut) -> @location(0) vec4<f32> {
    if (in.color.a <= 0.0) {
        discard;
    }
    // Dashes of 6 points and gaps of 4, as on the 2D map
    let along = in.along / in.w;
    if (along >= 0.0 && fract(along / (10.0 * u.viewport.w)) > 0.6) {
        discard;
    }
    return vec4<f32>(in.color.rgb * in.color.a, in.color.a);
}

// The finished image into the host's frame

struct BlitOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@vertex
fn vs_blit(@builtin(vertex_index) index: u32) -> BlitOut {
    // One triangle over the whole viewport
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    var out: BlitOut;
    out.clip = vec4<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0, 0.0, 1.0);
    out.uv = vec2<f32>(x, y);
    return out;
}

// The sky: from each pixel, the way it looks from the eye, its height above the horizon giving
// its color. `model` holds the camera's right and up, scaled to the edges of the view, and its
// forward; `color` the zenith, `fog_color` the horizon

struct SkyOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) ndc: vec2<f32>,
};

@vertex
fn vs_sky(@builtin(vertex_index) index: u32) -> SkyOut {
    let x = f32((index << 1u) & 2u);
    let y = f32(index & 2u);
    var out: SkyOut;
    out.ndc = vec2<f32>(x * 2.0 - 1.0, 1.0 - y * 2.0);
    out.clip = vec4<f32>(out.ndc, 1.0, 1.0);
    return out;
}

@fragment
fn fs_sky(in: SkyOut) -> @location(0) vec4<f32> {
    let way = normalize(
        u.model[2].xyz + in.ndc.x * u.model[0].xyz + in.ndc.y * u.model[1].xyz
    );
    // The light of the air the way goes through, against black space
    let rgb = air_sky(way);
    return vec4<f32>(rgb, 1.0);
}

// The stars behind the globe, an instance each: a square facing the eye on the way to the star,
// at no distance, as far as the view goes, so that the land hides it. `model` turns the ways
// from the frame of the sky into the view's; `color` holds how much the stars show, in its
// alpha; `viewport` the pixels of a point, in place of a line's width

struct StarOut {
    @builtin(position) clip: vec4<f32>,
    // From the middle of the star's disc, 1 at its edge
    @location(0) corner: vec2<f32>,
    @location(1) light: vec3<f32>,
};

// Half the width of the narrowest star drawn, in pixels: a narrower one would go out between
// two pixels and flicker as the sky turns. It is drawn that wide, as much fainter
const STAR_NARROWEST: f32 = 1.25;

@vertex
fn vs_star(
    @builtin(vertex_index) index: u32,
    // The way to the star in the frame of the sky, and half its width in points
    @location(0) star: vec4<f32>,
    @location(1) light: f32,
    @location(2) tint: vec4<f32>,
) -> StarOut {
    var out: StarOut;
    out.corner = vec2<f32>(f32(index & 1u), f32(index >> 1u)) * 2.0 - 1.0;
    out.light = vec3<f32>(0.0);
    // Until it is known in the view: nothing of it is drawn
    out.clip = vec4<f32>(0.0, 0.0, -1.0, 1.0);
    let way = (u.model * vec4<f32>(star.xyz, 0.0)).xyz;
    let at = u.view_proj * vec4<f32>(way, 0.0);
    let wanted = star.w * u.viewport.z;
    let half = max(wanted, STAR_NARROWEST);
    let size = 2.0 * half / u.viewport.xy;
    // Behind the eye or off the view: left there, before the walk through the air
    if (at.w <= 0.0 || any(abs(at.xy) > (vec2<f32>(1.0) + size) * at.w)) {
        return out;
    }
    // Through the air, as much of its light as the sky leaves of the black behind it: at night,
    // dark, it leaves them all but toward the horizon
    let clear = mix(AIR_SKY, AIR_THICK, u.sun.w);
    let shown = u.color.a * exp(-air_through(way, 1e12) / clear);
    out.light = tint.rgb * (light * shown * wanted * wanted / (half * half));
    out.clip = vec4<f32>(at.xy + out.corner * size * at.w, at.w, at.w);
    return out;
}

// A star is a point of light: its disc is brightest in the middle, and gone at its edge. Added
// to the sky behind it
@fragment
fn fs_star(in: StarOut) -> @location(0) vec4<f32> {
    let glow = max(1.0 - dot(in.corner, in.corner), 0.0);
    return vec4<f32>(in.light * glow, 0.0);
}

// The symbols over the map, an instance each: a square facing the eye around its disc, of its
// size in pixels whatever its distance. The uniforms give the projection and the view's size.

struct SymbolOut {
    @builtin(position) clip: vec4<f32>,
    // From the middle of the disc, in pixels
    @location(0) offset: vec2<f32>,
    // The disc's radius to the middle of its ring, and the ring's width, in pixels
    @location(1) @interpolate(flat) size: vec2<f32>,
    @location(2) @interpolate(flat) color: vec4<f32>,
    @location(3) @interpolate(flat) ring: vec4<f32>,
};

@vertex
fn vs_symbol(
    @builtin(vertex_index) index: u32,
    // Where the disc is from the eye, and its radius in pixels
    @location(0) disc: vec4<f32>,
    @location(1) color: vec4<f32>,
    @location(2) ring: vec4<f32>,
    @location(3) ring_width: f32,
) -> SymbolOut {
    var out: SymbolOut;
    let corner = vec2<f32>(f32(index & 1u), f32(index >> 1u)) * 2.0 - 1.0;
    // Out to the ring's edge, and a pixel more for it to fade into
    out.offset = corner * (disc.w + ring_width * 0.5 + 1.0);
    out.size = vec2<f32>(disc.w, ring_width);
    out.color = vec4<f32>(linear(color.rgb), color.a);
    out.ring = vec4<f32>(linear(ring.rgb), ring.a);
    // Until it is known in the view: nothing of it is drawn
    out.clip = vec4<f32>(0.0, 0.0, -1.0, 1.0);
    let at = u.view_proj * vec4<f32>(disc.xyz, 1.0);
    if (at.w <= 0.0) {
        return out;
    }
    out.clip = vec4<f32>(at.xy + out.offset * 2.0 / u.viewport.xy * at.w, 0.0, at.w);
    return out;
}

// A disc with its ring over its edge, each fading over a pixel across its own edge
@fragment
fn fs_symbol(in: SymbolOut) -> @location(0) vec4<f32> {
    let from_middle = length(in.offset);
    let disc = clamp(in.size.x - in.size.y * 0.5 - from_middle + 0.5, 0.0, 1.0);
    let whole = clamp(in.size.x + in.size.y * 0.5 - from_middle + 0.5, 0.0, 1.0);
    let filled = disc * in.color.a;
    let ringed = (whole - disc) * in.ring.a;
    // Premultiplied, as the hosts blend
    return vec4<f32>(in.color.rgb * filled + in.ring.rgb * ringed, filled + ringed);
}

// The names of the map, over the image of the view: a corner of a letter, placed on the view
// by its host, with where it is in the image of the glyphs and its color. The color and the
// glyph are in sRGB, their alpha in their colors, and so is what they are drawn over.

struct NameOut {
    @builtin(position) clip: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
};

@vertex
fn vs_name(
    @location(0) at: vec2<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) color: vec4<f32>,
) -> NameOut {
    var out: NameOut;
    out.clip = vec4<f32>(at, 0.0, 1.0);
    out.uv = uv;
    out.color = color;
    return out;
}

@fragment
fn fs_name_gamma(in: NameOut) -> @location(0) vec4<f32> {
    return in.color * textureSample(image, image_sampler, in.uv);
}

// Onto a frame that turns linear light to sRGB itself
@fragment
fn fs_name_linear(in: NameOut) -> @location(0) vec4<f32> {
    let c = in.color * textureSample(image, image_sampler, in.uv);
    return vec4<f32>(linear(c.rgb), c.a);
}

@fragment
fn fs_blit_linear(in: BlitOut) -> @location(0) vec4<f32> {
    return textureSample(image, image_sampler, in.uv);
}

@fragment
fn fs_blit_gamma(in: BlitOut) -> @location(0) vec4<f32> {
    let c = textureSample(image, image_sampler, in.uv);
    return vec4<f32>(gamma(c.rgb), c.a);
}
