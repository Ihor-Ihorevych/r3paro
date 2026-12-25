//! Meshes drawn with a per-frame transform (actors that move, animate or appear at run time).

use std::cell::RefCell;
use std::collections::HashMap;

use glam::Mat4;
use hp3_assets::loader::{Image, MaterialBlend, ObjKey};
use wgpu::util::DeviceExt;

use crate::gpu::{GpuScene, Renderer, DEPTH_FORMAT};
use crate::meshes::MeshGeom;
use crate::scene::{Camera, Vertex};

/// Posed vertex bytes uploaded and actor draw calls made since the last `take_draw_counts` (for the perf log).
static POSED_BYTES: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static ACTOR_DRAWS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static UPLOAD_NS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// (posed vertex bytes, actor draw calls, nanoseconds spent uploading posed vertices) since the last call.
pub fn take_draw_counts() -> (u64, u64, u64) {
    use std::sync::atomic::Ordering::Relaxed;
    (POSED_BYTES.swap(0, Relaxed), ACTOR_DRAWS.swap(0, Relaxed), UPLOAD_NS.swap(0, Relaxed))
}

const SHADER: &str = r#"
// (The camera's block `globals` and its helpers come from `fx::globals_wgsl`.)
// One light as the original hands it to Direct3D: a = position and kind (0 point, 1 sun, 2 spot), b = direction and range,
// c = diffuse color and cos(phi/2), d = attenuation 0, 1, 2 and cos(theta/2).
struct Light { a: vec4<f32>, b: vec4<f32>, c: vec4<f32>, d: vec4<f32> };
// The model matrix, the actor's ambient light (w = how many lights), extra.x = how much of it is faded out (0 solid) and its lights.
struct Model { model: mat4x4<f32>, ambient: vec4<f32>, extra: vec4<f32>, lights: array<Light, 8> };
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;
@group(2) @binding(0) var<uniform> m: Model;

struct VsOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) light: vec3<f32>, @location(2) fade: f32, @location(3) world: vec3<f32>, @location(4) wnorm: vec3<f32> };

// Fixed-function style lighting per vertex (smooth, clamped to 0..1 before it modulates the texture, doubled).
@vertex fn vs(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) light_uv: vec2<f32>,
              @location(3) normal: vec3<f32>) -> VsOut {
    var o: VsOut;
    let wp = m.model * vec4<f32>(position, 1.0);
    o.pos = squeeze(globals.view_proj * wp);
    o.uv = uv;
    o.fade = 1.0 - m.extra.x;
    o.world = wp.xyz;
    o.wnorm = vec3<f32>(0.0);
    // A normal a thousand long marks a surface that lights itself (a glowing orb): full brightness (the output is doubled).
    if (length(normal) > 100.0) {
        o.light = vec3<f32>(0.5);
        return o;
    }
    let n = normalize((m.model * vec4<f32>(normal, 0.0)).xyz);
    o.wnorm = n;
    var lit = m.ambient.rgb;
    let count = i32(m.ambient.w);
    for (var i = 0; i < count; i = i + 1) {
        let l = m.lights[i];
        let kind = u32(l.a.w);
        if (kind == 1u) {
            lit = lit + l.c.rgb * max(dot(n, -l.b.xyz), 0.0);
        } else {
            let to = l.a.xyz - wp.xyz;
            let d = length(to);
            if (d < l.b.w && d > 0.001) {
                let att = 1.0 / (l.d.x + l.d.y * d + l.d.z * d * d);
                let dir = to / d;
                var f = max(dot(n, dir), 0.0);
                if (kind == 2u) {
                    let rho = dot(-dir, l.b.xyz);
                    if (rho <= l.c.w) { f = 0.0; } else if (rho < l.d.w) { f = f * (rho - l.c.w) / (l.d.w - l.c.w); }
                }
                lit = lit + l.c.rgb * f * att;
            }
        }
    }
    o.light = clamp(lit, vec3<f32>(0.0), vec3<f32>(1.0));
    return o;
}

@fragment fn fs(i: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, i.uv);
    let cover = coverage(c.a);
    if (cover <= 0.0) { discard; }
    var light = i.light;
    // Receives the characters' shadow like the level does (self-lit orbs, with no normal, do not).
    if (dot(i.wnorm, i.wnorm) > 0.0) {
        let s = actor_shadow_term(i.world, normalize(i.wnorm), i.pos.xy, 3.0);
        light = light * s * mix(vec3<f32>(0.88, 0.94, 1.0), vec3<f32>(1.0), s);
        light = light + rim(normalize(i.wnorm), i.world);
    }
    return vec4<f32>(finish(c.rgb * light * 2.0, i.world, i.pos.w), cover);
}

// The rim light (`fx.y`): where the surface turns away from the viewer it catches a soft light of the actor's surroundings
// (its ambient, a little lifted so it shows in dark rooms), which lifts the characters off the background. The normal may face
// either way (two-sided sections), so only how much it turns away counts.
fn rim(n: vec3<f32>, world: vec3<f32>) -> vec3<f32> {
    if (globals.fx.y < 0.5) { return vec3<f32>(0.0); }
    let v = normalize(globals.cam.xyz - world);
    let edge = pow(1.0 - clamp(abs(dot(n, v)), 0.0, 1.0), 3.0);
    return edge * 0.25 * clamp(m.ambient.rgb * 2.5 + vec3<f32>(0.12), vec3<f32>(0.0), vec3<f32>(1.0));
}

// Sections blended by their alpha (flame cards): nothing is cut out, the alpha goes to the blend.
@fragment fn fs_blend(i: VsOut) -> @location(0) vec4<f32> {
    let c = textureSample(tex, samp, i.uv);
    if (c.a < 0.01) { discard; }
    return vec4<f32>(tonemap(c.rgb * i.light * 2.0), c.a * i.fade * fog_factor(i.pos.w) * (1.0 - height_fog(i.world)));
}
"#;

/// The actors' whole shader: the characters' shadow (group 3), the camera's block and helpers, and the actors' own code.
pub(crate) fn dynamic_wgsl() -> String {
    format!("{}{}{}", crate::shadow::actor_shadow_wgsl(3), crate::fx::globals_wgsl(), SHADER)
}

/// Stride of one model matrix in the instance buffer (uniform offsets must be 256-aligned).
const STRIDE: u64 = 768;

/// Bytes of one actor's uniform block: model matrix, ambient (with the light count) and eight lights.
const MODEL_BYTES: u64 = 64 + 16 + 16 + 8 * 64;


/// A soft shadow on the ground under a moving actor: a quad lying on the surface, darkest in the middle and fading out
/// to its edge (not part of the original game).
#[derive(Clone, Copy, Debug)]
pub struct BlobShadow {
    pub center: glam::Vec3,
    /// Half-extents of the quad as world vectors (the shadow is an ellipse inside it).
    pub axis_u: glam::Vec3,
    pub axis_v: glam::Vec3,
    /// Darkness in the middle, 0 to 1.
    pub opacity: f32,
}

const SHADOW_SHADER: &str = r#"
struct VsOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32>, @location(1) opacity: f32 };
@vertex fn vs(@builtin(vertex_index) vi: u32, @location(0) c: vec4<f32>, @location(1) u: vec4<f32>, @location(2) v: vec4<f32>) -> VsOut {
    var corners = array<vec2<f32>, 4>(vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, 1.0));
    let q = corners[vi];
    var o: VsOut;
    o.pos = squeeze(globals.view_proj * vec4<f32>(c.xyz + u.xyz * q.x + v.xyz * q.y, 1.0));
    o.uv = q;
    o.opacity = c.w;
    return o;
}
@fragment fn fs(i: VsOut) -> @location(0) vec4<f32> {
    let r = length(i.uv);
    if (r >= 1.0) { discard; }
    // A soft bell, fading to nothing at the edge (the output is blended in linear light, which makes a shadow look lighter, so it is strong).
    let s = 1.0 - r * r;
    var a = i.opacity * s * (0.75 + 0.25 * s);
    if (globals.fog.z > 0.5) {
        a = a * clamp((globals.fog.y - 1.0 / i.pos.w) / max(globals.fog.y - globals.fog.x, 1.0), 0.0, 1.0);
    }
    return vec4<f32>(0.0, 0.0, 0.0, a);
}
"#;

/// The characters' shadow of one frame: the pawns (indices into the frame's meshes) that cast it, the light they cast it
/// from and the spot the map is centred on.
#[derive(Clone, Debug)]
pub struct ActorShadowCfg {
    /// The way the light travels (down and along).
    pub direction: glam::Vec3,
    /// The middle of the casters (the map covers `ACTOR_SHADOW_RANGE` units around it).
    pub center: glam::Vec3,
    /// How dark the shadow is where it falls, 0 to 1.
    pub strength: f32,
    pub casters: Vec<usize>,
    /// Half the depth the map covers along the light, when the default is too short (a rider high above the ground it shades).
    pub depth: Option<f32>,
}

/// Half the width, in units, of the area the characters' shadow map covers (`HP3_ACTOR_SHADOW_RANGE`).
fn actor_shadow_range() -> f32 {
    static RANGE: std::sync::OnceLock<f32> = std::sync::OnceLock::new();
    *RANGE.get_or_init(|| std::env::var("HP3_ACTOR_SHADOW_RANGE").ok().and_then(|v| v.parse().ok()).unwrap_or(400.0))
}

/// Draws the casters' depth: position and texture only, cut-out sections alpha-tested.
const CASTER_SHADER: &str = r#"
struct LightVp { view_proj: mat4x4<f32> };
struct Model { model: mat4x4<f32>, ambient: vec4<f32>, extra: vec4<f32>, lights: array<vec4<f32>, 32> };
@group(0) @binding(0) var<uniform> lv: LightVp;
@group(1) @binding(0) var tex: texture_2d<f32>;
@group(1) @binding(1) var samp: sampler;
@group(2) @binding(0) var<uniform> m: Model;
struct VsOut { @builtin(position) pos: vec4<f32>, @location(0) uv: vec2<f32> };
@vertex fn vs(@location(0) position: vec3<f32>, @location(1) uv: vec2<f32>, @location(2) light_uv: vec2<f32>, @location(3) normal: vec3<f32>) -> VsOut {
    var o: VsOut;
    o.pos = lv.view_proj * (m.model * vec4<f32>(position, 1.0));
    o.uv = uv;
    return o;
}
@fragment fn fs(i: VsOut) {
    if (textureSample(tex, samp, i.uv).a < 0.5) { discard; }
}
"#;

/// Floats in the characters' shadow uniform (`shadow::ACTOR_UNIFORM_BYTES`).
const ACTOR_UNIFORM_FLOATS: usize = crate::shadow::ACTOR_UNIFORM_BYTES as usize / 4;

/// Where the casters lie as the light sees them, for the receivers' quick test: one circle per caster drawn into the map, in
/// the first map's clip units (`first`, an orthographic matrix `half` units wide each way), each as [x, y, radius squared, 0],
/// and first a circle around them all. A circle is the caster's sphere (around its pose) widened by `reach` units, the
/// farthest a shadow's blur spreads past its outline. More casters than the uniform holds are merged, the pair whose joint
/// circle is smallest first. No casters: an empty list and a circle no point is in.
fn caster_circles(cfg: &ActorShadowCfg, meshes: &[(&GpuMesh, Mat4, ActorLight)], first: &Mat4, half: f32, reach: f32) -> ([f32; 4], Vec<[f32; 4]>) {
    let mut circles: Vec<(glam::Vec2, f32)> = cfg
        .casters
        .iter()
        .filter_map(|&i| meshes.get(i))
        .filter(|(_, _, light)| light.fade <= 0.0)
        .map(|(mesh, world, _)| {
            let (centre, radius) = mesh.world_sphere(*world);
            (first.project_point3(centre).truncate(), (radius + reach) / half)
        })
        .collect();
    // The circle holding two circles.
    let join = |a: (glam::Vec2, f32), b: (glam::Vec2, f32)| {
        let d = a.0.distance(b.0);
        if d + b.1 <= a.1 {
            a
        } else if d + a.1 <= b.1 {
            b
        } else {
            let r = (d + a.1 + b.1) * 0.5;
            (a.0 + (b.0 - a.0) * ((r - a.1) / d.max(1e-6)), r)
        }
    };
    let all = circles.iter().copied().reduce(join).map_or([0.0; 4], |(c, r)| [c.x, c.y, r * r, 0.0]);
    while circles.len() > crate::shadow::MAX_CASTER_CIRCLES {
        let mut best = (0, 1, f32::MAX);
        for i in 0..circles.len() {
            for j in i + 1..circles.len() {
                let r = join(circles[i], circles[j]).1;
                if r < best.2 {
                    best = (i, j, r);
                }
            }
        }
        let merged = join(circles[best.0], circles[best.1]);
        circles.swap_remove(best.1);
        circles[best.0] = merged;
    }
    (all, circles.into_iter().map(|(c, r)| [c.x, c.y, r * r, 0.0]).collect())
}

/// Bytes of one shadow in the instance buffer: centre and opacity, then the two axes.
const SHADOW_BYTES: u64 = 48;
const SHADOW_CAPACITY: u64 = 256;
struct MeshDraw {
    /// The `MeshGeom` batch this draw came from.
    batch: usize,
    bind: wgpu::BindGroup,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
    blend: MaterialBlend,
    one_sided: bool,
    /// A skeletal mesh's vertices in its latest pose (empty until it is first posed): drawn from the frame's posed buffer.
    posed: RefCell<Vec<u8>>,
}

/// One light on an actor, fitted the way the original's Direct3D renderer gives it to the hardware.
#[derive(Clone, Copy, Debug, Default)]
pub struct ShaderLight {
    /// 0 point, 1 sunlight, 2 spotlight.
    pub kind: u32,
    pub position: glam::Vec3,
    /// A sun's or spotlight's direction (the way the light shines).
    pub direction: glam::Vec3,
    /// Diffuse color (already faded and scaled).
    pub color: glam::Vec3,
    /// Direct3D attenuation factors: the light reaches a vertex at 1 / (a0 + a1 d + a2 d^2).
    pub atten: [f32; 3],
    pub range: f32,
    /// Spotlight cones: cosine of half the outer and of half the inner angle.
    pub cos_phi: f32,
    pub cos_theta: f32,
}

/// What lights an actor: ambient light and up to eight lights.
#[derive(Clone, Debug, Default)]
pub struct ActorLight {
    pub ambient: glam::Vec3,
    pub lights: Vec<ShaderLight>,
    /// How much of the actor is faded out (0 solid, 1 gone): a faded actor is drawn blended, whatever its materials are.
    pub fade: f32,
}

/// A mesh uploaded once and drawn at any number of transforms.
pub struct GpuMesh {
    draws: Vec<MeshDraw>,
    pub local: Mat4,
    /// The middle of the mesh's bounding box in its own space: what the original lights it from (its picture sphere's centre).
    pub bounds_centre: glam::Vec3,
    /// Half the diagonal of the mesh's bounding box, in its own space.
    pub bounds_radius: f32,
    /// The middle and half diagonal of the box around the latest pose (`write_points`), in the mesh's own space: an arm
    /// raised to cast reaches out of the box of the mesh as built.
    posed_bounds: std::cell::Cell<Option<(glam::Vec3, f32)>>,
}

impl GpuMesh {
    /// A sphere holding the mesh as drawn at `world` (actor space to world): around its latest pose when it has one.
    fn world_sphere(&self, world: Mat4) -> (glam::Vec3, f32) {
        let m = world * self.local;
        let scale = m.x_axis.truncate().length().max(m.y_axis.truncate().length()).max(m.z_axis.truncate().length());
        let (centre, radius) = self.posed_bounds.get().unwrap_or((self.bounds_centre, self.bounds_radius));
        (m.transform_point3(centre), radius * scale)
    }
}

/// The actors' pipelines for one sample count.
struct DynPipes {
    opaque: wgpu::RenderPipeline,
    /// The same without the backs of the surfaces, for actors as built and for mirrored ones (whose triangles turn the other way).
    opaque_front: [wgpu::RenderPipeline; 2],
    /// Sections blended by alpha and added by alpha: depth-tested, not written.
    alpha: wgpu::RenderPipeline,
    additive: wgpu::RenderPipeline,
    /// The soft blob shadows on the ground.
    blob: wgpu::RenderPipeline,
}

/// What the actors' pipelines are made from (kept, so the MSAA set can be made when first wanted).
struct DynSource {
    layout: wgpu::PipelineLayout,
    shader: wgpu::ShaderModule,
    blob_layout: wgpu::PipelineLayout,
    blob_shader: wgpu::ShaderModule,
    format: wgpu::TextureFormat,
}

impl DynSource {
    fn pipes(&self, d: &wgpu::Device, samples: u32) -> DynPipes {
        let multisample = wgpu::MultisampleState { count: samples, ..Default::default() };
        // `blend` None: opaque and cut-out sections (depth written); Some: blended with the given factors, depth only tested.
        let make = |label: &str, fs: &str, blend: Option<wgpu::BlendState>, cull_mode: Option<wgpu::Face>| {
            d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&self.layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some("vs"),
                    buffers: &[wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<Vertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &crate::gpu::VERTEX_ATTRIBUTES,
                    }],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some(fs),
                    targets: &[Some(wgpu::ColorTargetState { format: self.format, blend, write_mask: wgpu::ColorWrites::ALL })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState { cull_mode, ..Default::default() },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: blend.is_none(),
                    depth_compare: wgpu::CompareFunction::Less,
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                // With MSAA, cut-out sections (hair, cloaks' edges) smooth their edges by alpha to coverage.
                multisample: wgpu::MultisampleState { count: samples, alpha_to_coverage_enabled: samples > 1 && blend.is_none(), ..Default::default() },
                multiview: None,
                cache: None,
            })
        };
        let additive = wgpu::BlendState {
            color: wgpu::BlendComponent { src_factor: wgpu::BlendFactor::SrcAlpha, dst_factor: wgpu::BlendFactor::One, operation: wgpu::BlendOperation::Add },
            alpha: wgpu::BlendComponent::OVER,
        };
        let blob = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("blob shadow"),
            layout: Some(&self.blob_layout),
            vertex: wgpu::VertexState {
                module: &self.blob_shader,
                entry_point: Some("vs"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: SHADOW_BYTES,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4, 2 => Float32x4],
                }],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &self.blob_shader,
                entry_point: Some("fs"),
                targets: &[Some(wgpu::ColorTargetState { format: self.format, blend: Some(wgpu::BlendState::ALPHA_BLENDING), write_mask: wgpu::ColorWrites::ALL })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState { topology: wgpu::PrimitiveTopology::TriangleStrip, cull_mode: None, ..Default::default() },
            // Tested against the picture, never written; pulled a little toward the viewer so the ground it lies on does not cut it.
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: false,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: Default::default(),
                bias: wgpu::DepthBiasState { constant: -4, slope_scale: -2.0, clamp: 0.0 },
            }),
            multisample,
            multiview: None,
            cache: None,
        });
        DynPipes {
            opaque: make("dynamic", "fs", None, None),
            opaque_front: [wgpu::Face::Back, wgpu::Face::Front].map(|f| make("dynamic one-sided", "fs", None, Some(f))),
            alpha: make("dynamic alpha", "fs_blend", Some(wgpu::BlendState::ALPHA_BLENDING), None),
            additive: make("dynamic additive", "fs_blend", Some(additive), None),
            blob,
        }
    }
}

pub struct Dynamic {
    source: DynSource,
    pipes: DynPipes,
    /// The same for four samples a pixel, made the first time MSAA is used.
    msaa_pipes: std::cell::OnceCell<DynPipes>,
    model_layout: wgpu::BindGroupLayout,
    /// The meshes' transforms and lights of a frame: one buffer (with its bind group and its capacity in meshes) per ring
    /// slot (`crate::gpu::next_slot`), and the slot of the frame being drawn.
    instances: RefCell<(Vec<(wgpu::Buffer, wgpu::BindGroup, u64)>, usize)>,
    images: RefCell<HashMap<ObjKey, wgpu::TextureView>>,
    posed: RefCell<PosedRing>,
    /// The blob shadows of a frame, a buffer per ring slot, and the slot last written.
    shadow_buffers: Vec<wgpu::Buffer>,
    shadow_slot: std::cell::Cell<usize>,
    shadow_count: std::cell::Cell<u32>,
    /// The characters' shadow map: its depth pipeline, the light matrix it reads and this frame's settings.
    caster_pipeline: wgpu::RenderPipeline,
    /// The light matrices of the shadow's maps, a buffer and its bind group per ring slot, and the slot last written.
    casters: Vec<(wgpu::Buffer, wgpu::BindGroup)>,
    caster_slot: std::cell::Cell<usize>,
    actor_shadow: RefCell<Option<ActorShadowCfg>>,
    /// The light direction and darkness the shadow has glided to so far.
    actor_shadow_smooth: RefCell<Option<(glam::Vec3, f32)>>,
}

/// The posed vertices of every skeletal mesh drawn in a frame go up in one write into one of three vertex buffers, used
/// in turn, and the draws read their part of it. Writing into a buffer the GPU may still be drawing from (each mesh's
/// own vertex buffer, as before) makes OpenGL drivers wait for the GPU: on a Mali phone that wait was 10 ms a frame.
#[derive(Default)]
struct PosedRing {
    buffers: [Option<wgpu::Buffer>; 3],
    next: usize,
    bytes: Vec<u8>,
}

impl Dynamic {
    pub fn new(r: &Renderer) -> Dynamic {
        let d = &r.device;
        let shader = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("dynamic"), source: wgpu::ShaderSource::Wgsl(dynamic_wgsl().into()) });
        let model_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("model"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(MODEL_BYTES),
                },
                count: None,
            }],
        });
        let layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("dynamic"),
            bind_group_layouts: &[r.globals_layout(), r.texture_layout(), &model_layout, &r.shadow_maps().layout],
            push_constant_ranges: &[],
        });
        let blob_shader = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("blob shadow"),
            source: wgpu::ShaderSource::Wgsl(format!("{}{}", crate::fx::globals_wgsl(), SHADOW_SHADER).into()),
        });
        let blob_layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("blob shadow"), bind_group_layouts: &[r.globals_layout()], push_constant_ranges: &[] });
        let source = DynSource { layout, shader, blob_layout, blob_shader, format: r.color_format };
        let pipes = source.pipes(d, 1);
        let shadow_buffers = (0..crate::gpu::RING)
            .map(|_| d.create_buffer(&wgpu::BufferDescriptor { label: Some("blob shadows"), size: SHADOW_CAPACITY * SHADOW_BYTES, usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false }))
            .collect();
        let caster_shader = d.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("character shadow"), source: wgpu::ShaderSource::Wgsl(CASTER_SHADER.into()) });
        let caster_light_layout = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("character shadow light"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: true, min_binding_size: wgpu::BufferSize::new(64) },
                count: None,
            }],
        });
        let caster_layout = d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("character shadow"),
            bind_group_layouts: &[&caster_light_layout, r.texture_layout(), &model_layout],
            push_constant_ranges: &[],
        });
        let caster_pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("character shadow"),
            layout: Some(&caster_layout),
            vertex: wgpu::VertexState {
                module: &caster_shader,
                entry_point: Some("vs"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &crate::gpu::VERTEX_ATTRIBUTES,
                }],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState { module: &caster_shader, entry_point: Some("fs"), targets: &[], compilation_options: Default::default() }),
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            // Pushed away from the light a little, so a surface does not shadow itself by rounding.
            depth_stencil: Some(wgpu::DepthStencilState {
                format: crate::shadow::ACTOR_SHADOW_FORMAT,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: Default::default(),
                bias: wgpu::DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 },
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        let casters = (0..crate::gpu::RING)
            .map(|_| {
                let caster_buffer = d.create_buffer(&wgpu::BufferDescriptor { label: Some("character shadow light"), size: 256 * crate::shadow::ACTOR_LAYERS as u64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
                let caster_bind = d.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &caster_light_layout,
                    entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &caster_buffer, offset: 0, size: wgpu::BufferSize::new(64) }) }],
                });
                (caster_buffer, caster_bind)
            })
            .collect();
        let instances = (0..crate::gpu::RING)
            .map(|_| {
                let (buffer, bind) = Self::instance_buffer(r, &model_layout, 256);
                (buffer, bind, 256)
            })
            .collect();
        Dynamic {
            source,
            pipes,
            msaa_pipes: std::cell::OnceCell::new(),
            model_layout,
            instances: RefCell::new((instances, 0)),
            images: RefCell::new(HashMap::new()),
            posed: RefCell::default(),
            shadow_buffers,
            shadow_slot: std::cell::Cell::new(0),
            shadow_count: std::cell::Cell::new(0),
            caster_pipeline,
            casters,
            caster_slot: std::cell::Cell::new(0),
            actor_shadow: RefCell::new(None),
            actor_shadow_smooth: RefCell::new(None),
        }
    }

    /// Whether the characters cast real shadows (`HP3_ACTOR_SHADOWS=0` turns them off): the blob under each is then their
    /// whole shadow, and otherwise only a small contact patch.
    pub fn actor_shadows_enabled(&self, _r: &Renderer) -> bool {
        crate::quality::actor_shadows()
    }

    /// The characters' shadow of the next frame (None: no shadow map this frame).
    ///
    /// The light and the darkness glide toward what the engine asks for (a few frames), so a shadow does not jump when the strongest
    /// light changes as the player walks past a torch, and does not blink when the player crosses between lights.
    pub fn set_actor_shadow(&self, cfg: Option<ActorShadowCfg>) {
        let mut smooth = self.actor_shadow_smooth.borrow_mut();
        let cfg = match cfg {
            Some(mut c) => {
                let (direction, strength) = match *smooth {
                    // Slerp-like: blend the directions and renormalise; when they point nearly opposite, take the new one.
                    Some((d, s)) => (
                        d.lerp(c.direction, 0.12).try_normalize().unwrap_or(c.direction),
                        s + (c.strength - s) * 0.12,
                    ),
                    None => (c.direction, c.strength),
                };
                *smooth = Some((direction, strength));
                c.direction = direction;
                c.strength = strength;
                Some(c)
            }
            None => {
                *smooth = None;
                None
            }
        };
        *self.actor_shadow.borrow_mut() = cfg;
    }

    /// The light's matrix for the characters' map, its uniform for the world shader and the depth range: an orthographic
    /// box around `cfg.center` looking along the light, its centre snapped to whole texels so the shadow does not crawl. The
    /// uniform ends with the casters' circles (see `caster_circles`).
    fn actor_shadow_light(&self, r: &Renderer, cfg: &ActorShadowCfg, meshes: &[(&GpuMesh, Mat4, ActorLight)]) -> (Vec<Mat4>, [f32; ACTOR_UNIFORM_FLOATS]) {
        let size = r.shadow_maps().actor_size as f32;
        let base = actor_shadow_range();
        // The low tier is one map of the base width; the high tier nests three, each four times as wide as the one before.
        let count = crate::quality::cascades().clamp(1, crate::shadow::ACTOR_LAYERS as usize);
        let halves: Vec<f32> = if count == 1 { vec![base] } else { (0..count).map(|i| base * 0.4 * 4.0f32.powi(i as i32)).collect() };
        let dir = cfg.direction.normalize_or_zero();
        let dir = if dir == glam::Vec3::ZERO { -glam::Vec3::Z } else { dir };
        let up = if dir.z.abs() > 0.95 { glam::Vec3::Y } else { glam::Vec3::Z };
        let view = Mat4::look_to_lh(glam::Vec3::ZERO, dir, up);
        let c = view.transform_point3(cfg.center);
        let mut u = [0.0f32; ACTOR_UNIFORM_FLOATS];
        let mut matrices = Vec::new();
        let (mut widths, mut ranges) = ([0.0f32; 4], [1.0f32; 4]);
        for (i, &half) in halves.iter().enumerate() {
            let texel = 2.0 * half / size;
            let (cx, cy) = ((c.x / texel).floor() * texel, (c.y / texel).floor() * texel);
            // Depth: far enough toward the light to catch anything that could shade the area, and as far past it as a long shadow reaches.
            let depth = cfg.depth.map_or(half * 1.5, |d| d.max(half * 1.5));
            let proj = Mat4::orthographic_lh(cx - half, cx + half, cy - half, cy + half, c.z - depth, c.z + depth);
            let vp = proj * view;
            u[i * 16..i * 16 + 16].copy_from_slice(&vp.to_cols_array());
            widths[i] = half;
            ranges[i] = depth * 2.0;
            matrices.push(vp);
        }
        let to_light = -dir;
        // How far past a caster's outline a receiver can still be shaded, in units: the widest blur (18 texels), the push off the
        // surface (up to 3 texels) and the sampler's own 2x2, with room to spare (28 in all), in the texels of the coarsest map in use.
        let reach = 28.0 * 2.0 * halves[halves.len() - 1] / size;
        let (all, circles) = caster_circles(cfg, meshes, &matrices[0], halves[0], reach);
        if std::env::var_os("HP3_SHADOW_DEBUG").is_some() {
            eprintln!("shadow circles (first map's clip units, radius): all {:?}, each {:?}", (all[0], all[1], all[2].sqrt()), circles.iter().map(|c| (c[0], c[1], c[2].sqrt())).collect::<Vec<_>>());
        }
        u[48..52].copy_from_slice(&[cfg.strength.clamp(0.0, 1.0), 1.0 / size, 0.6, count as f32]);
        let early_stop = if crate::quality::high_shadows() { 0.0 } else { 1.0 };
        u[52..56].copy_from_slice(&[to_light.x, to_light.y, to_light.z, early_stop]);
        u[56..60].copy_from_slice(&widths);
        u[60..64].copy_from_slice(&ranges);
        u[64..68].copy_from_slice(&all);
        for (k, circle) in circles.iter().enumerate() {
            u[68 + k * 4..72 + k * 4].copy_from_slice(circle);
        }
        (matrices, u)
    }

    /// Makes `view` the texture every mesh uploaded from now on takes for `key` (a video's picture the caller keeps rewriting).
    pub fn use_texture_view(&self, key: ObjKey, view: wgpu::TextureView) {
        self.images.borrow_mut().insert(key, view);
    }

    /// Whether `key` already has a texture uploaded (or put there by `use_texture_view`).
    pub fn has_texture(&self, key: &ObjKey) -> bool {
        self.images.borrow().contains_key(key)
    }

    /// The soft shadows to draw this frame (replaces last frame's).
    pub fn set_shadows(&self, r: &Renderer, shadows: &[BlobShadow]) {
        let n = shadows.len().min(SHADOW_CAPACITY as usize);
        let mut data = Vec::with_capacity(n * 12);
        for s in &shadows[..n] {
            data.extend_from_slice(&[s.center.x, s.center.y, s.center.z, s.opacity, s.axis_u.x, s.axis_u.y, s.axis_u.z, 0.0, s.axis_v.x, s.axis_v.y, s.axis_v.z, 0.0]);
        }
        if n > 0 {
            let slot = crate::gpu::next_slot(self.shadow_slot.get());
            self.shadow_slot.set(slot);
            r.queue.write_buffer(&self.shadow_buffers[slot], 0, bytemuck::cast_slice(&data));
        }
        self.shadow_count.set(n as u32);
    }

    fn instance_buffer(r: &Renderer, layout: &wgpu::BindGroupLayout, capacity: u64) -> (wgpu::Buffer, wgpu::BindGroup) {
        let buffer = r.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("instances"),
            size: capacity * STRIDE,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = r.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding { buffer: &buffer, offset: 0, size: wgpu::BufferSize::new(MODEL_BYTES) }),
            }],
        });
        (buffer, bind)
    }

    /// Uploads a mesh, sharing textures with earlier uploads.
    pub fn upload(&self, r: &Renderer, geom: &MeshGeom, images: &dyn Fn(&ObjKey) -> Option<std::rc::Rc<Image>>) -> GpuMesh {
        self.upload_with_movie(r, geom, images, None)
    }

    /// Like `upload`; the sections whose skin is a video (`MeshBatch::placeholder`) sample `movie`, a texture the caller keeps
    /// writing the video's frames into.
    pub fn upload_with_movie(&self, r: &Renderer, geom: &MeshGeom, images: &dyn Fn(&ObjKey) -> Option<std::rc::Rc<Image>>, movie: Option<&wgpu::TextureView>) -> GpuMesh {
        let mut draws = Vec::new();
        for (bi, b) in geom.batches.iter().enumerate() {
            if b.indices.is_empty() {
                continue;
            }
            let view = {
                let mut cache = self.images.borrow_mut();
                match &b.texture {
                    Some(k) => {
                        if !cache.contains_key(k)
                            && let Some(img) = images(k)
                        {
                            cache.insert(k.clone(), r.upload_view(img.width, img.height, &img.rgba));
                        }
                        cache.get(k).cloned()
                    }
                    None => None,
                }
            };
            let grey = if b.placeholder { 95 } else { 200 };
            let view = match (b.placeholder, movie) {
                (true, Some(m)) => m.clone(),
                _ => view.unwrap_or_else(|| r.upload_view(1, 1, &[grey, grey, grey, 255])),
            };
            let bind = r.texture_bind(&view);
            let vertices = r.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&b.vertices),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            });
            let indices = r.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: None,
                contents: bytemuck::cast_slice(&b.indices),
                usage: wgpu::BufferUsages::INDEX,
            });
            draws.push(MeshDraw { batch: bi, bind, vertices, indices, count: b.indices.len() as u32, blend: b.blend, one_sided: b.one_sided, posed: RefCell::default() });
        }
        let (mut lo, mut hi) = (glam::Vec3::splat(f32::MAX), glam::Vec3::splat(f32::MIN));
        for v in geom.batches.iter().flat_map(|b| b.vertices.iter()) {
            let p = glam::Vec3::from(v.position);
            lo = lo.min(p);
            hi = hi.max(p);
        }
        let bounds_centre = if lo.x <= hi.x { (lo + hi) * 0.5 } else { glam::Vec3::ZERO };
        let bounds_radius = if lo.x <= hi.x { (hi - lo).length() * 0.5 } else { 0.0 };
        GpuMesh { draws, local: geom.local, bounds_centre, bounds_radius, posed_bounds: std::cell::Cell::new(None) }
    }

    /// Moves an uploaded skeletal mesh's vertices to posed `points` (indexed like the mesh's points), from the next draw on.
    pub fn write_points(&self, _r: &Renderer, mesh: &GpuMesh, geom: &MeshGeom, points: &[glam::Vec3]) {
        let (lo, hi) = points.iter().fold((glam::Vec3::splat(f32::MAX), glam::Vec3::splat(f32::MIN)), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        mesh.posed_bounds.set((lo.x <= hi.x).then(|| ((lo + hi) * 0.5, (hi - lo).length() * 0.5)));
        let normals = crate::meshes::point_normals(geom, points);
        for d in &mesh.draws {
            let Some(b) = geom.batches.get(d.batch) else { continue };
            if b.points.len() != b.vertices.len() {
                continue;
            }
            let mut out = d.posed.borrow_mut();
            out.clear();
            out.reserve(b.vertices.len() * std::mem::size_of::<Vertex>());
            for (v, &p) in b.vertices.iter().zip(&b.points) {
                let normal = normals.get(p as usize).copied().unwrap_or(glam::Vec3::Z);
                let v = Vertex { position: points.get(p as usize).map(|p| p.to_array()).unwrap_or(v.position), color: normal.to_array(), ..*v };
                out.extend_from_slice(bytemuck::bytes_of(&v));
            }
        }
    }

    /// Puts the posed vertices of this frame's meshes into the next buffer of the ring with one write. Returns the buffer and,
    /// for each mesh and each of its draws, the part of the buffer holding that draw's vertices (None: the draw uses the
    /// mesh's own vertex buffer).
    fn upload_posed(&self, r: &Renderer, meshes: &[(&GpuMesh, Mat4, ActorLight)]) -> (Option<wgpu::Buffer>, Vec<Vec<Option<(u64, u64)>>>) {
        let mut ring = self.posed.borrow_mut();
        let PosedRing { buffers, next, bytes } = &mut *ring;
        bytes.clear();
        let mut parts = Vec::with_capacity(meshes.len());
        for (mesh, _, _) in meshes {
            let mut mine = Vec::with_capacity(mesh.draws.len());
            for d in &mesh.draws {
                let posed = d.posed.borrow();
                if posed.is_empty() {
                    mine.push(None);
                } else {
                    let start = bytes.len() as u64;
                    bytes.extend_from_slice(&posed);
                    mine.push(Some((start, posed.len() as u64)));
                }
            }
            parts.push(mine);
        }
        if bytes.is_empty() {
            return (None, parts);
        }
        let started = std::time::Instant::now();
        let needed = (bytes.len() as u64).next_multiple_of(wgpu::COPY_BUFFER_ALIGNMENT);
        bytes.resize(needed as usize, 0);
        let slot = *next;
        *next = (slot + 1) % buffers.len();
        if buffers[slot].as_ref().is_none_or(|b| b.size() < needed) {
            buffers[slot] = Some(r.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("posed vertices"),
                size: needed.next_power_of_two().max(1 << 16),
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        let buffer = buffers[slot].clone().expect("made above");
        r.queue.write_buffer(&buffer, 0, bytes);
        POSED_BYTES.fetch_add(needed, std::sync::atomic::Ordering::Relaxed);
        UPLOAD_NS.fetch_add(started.elapsed().as_nanos() as u64, std::sync::atomic::Ordering::Relaxed);
        (Some(buffer), parts)
    }

    /// Draws the static scene and the meshes at their transforms (actor space to world) in one pass.
    pub fn draw(
        &self,
        r: &Renderer,
        scene: &GpuScene,
        meshes: &[(&GpuMesh, Mat4, ActorLight)],
        camera: &Camera,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        aspect: f32,
    ) -> wgpu::CommandBuffer {
        self.draw_full(r, scene, meshes, None, camera, color, depth, aspect)
    }

    /// Like `draw`, with a frame of particles drawn last in the same pass.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_full(
        &self,
        r: &Renderer,
        scene: &GpuScene,
        meshes: &[(&GpuMesh, Mat4, ActorLight)],
        particles: Option<(&crate::particles::ParticleRenderer, &crate::particles::ParticleDraw)>,
        camera: &Camera,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        aspect: f32,
    ) -> wgpu::CommandBuffer {
        let target = crate::gpu::Target { color, depth, msaa: None, depth_readable: false };
        self.draw_frame(r, scene, meshes, particles, camera, &target, aspect)
    }

    /// The pipelines for `samples` a pixel.
    fn pipes_for(&self, r: &Renderer, samples: u32) -> &DynPipes {
        if samples > 1 { self.msaa_pipes.get_or_init(|| self.source.pipes(&r.device, samples)) } else { &self.pipes }
    }

    /// Draws a frame into `target` (a window's: see `FrameTargets`): the scene, the meshes and the particles. With soft
    /// particles on (and a target whose depth can be read) the particles get a pass of their own after the scene's, which reads
    /// its depth; otherwise they are drawn last in the scene's pass.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_frame(
        &self,
        r: &Renderer,
        scene: &GpuScene,
        meshes: &[(&GpuMesh, Mat4, ActorLight)],
        particles: Option<(&crate::particles::ParticleRenderer, &crate::particles::ParticleDraw)>,
        camera: &Camera,
        target: &crate::gpu::Target<'_>,
        aspect: f32,
    ) -> wgpu::CommandBuffer {
        let soft = particles.is_some() && target.depth_readable && crate::quality::soft_particles();
        let (posed_buffer, posed_parts) = self.upload_posed(r, meshes);
        {
            let mut ring = self.instances.borrow_mut();
            ring.1 = crate::gpu::next_slot(ring.1);
            let slot = ring.1;
            let inst = &mut ring.0[slot];
            if (meshes.len() as u64) > inst.2 {
                let cap = (meshes.len() as u64).next_power_of_two();
                let (b, g) = Self::instance_buffer(r, &self.model_layout, cap);
                *inst = (b, g, cap);
            }
            let mut data = vec![0u8; (meshes.len() as u64 * STRIDE) as usize];
            for (i, (mesh, world, light)) in meshes.iter().enumerate() {
                let m = (*world * mesh.local).to_cols_array();
                let off = i * STRIDE as usize;
                data[off..off + 64].copy_from_slice(bytemuck::cast_slice(&m));
                let n = light.lights.len().min(8);
                data[off + 64..off + 80].copy_from_slice(bytemuck::cast_slice(&light.ambient.extend(n as f32).to_array()));
                data[off + 80..off + 96].copy_from_slice(bytemuck::cast_slice(&[light.fade, 0.0, 0.0, 0.0f32]));
                for (k, l) in light.lights.iter().take(8).enumerate() {
                    let at = off + 96 + k * 64;
                    let rows: [[f32; 4]; 4] = [
                        [l.position.x, l.position.y, l.position.z, l.kind as f32],
                        [l.direction.x, l.direction.y, l.direction.z, l.range],
                        [l.color.x, l.color.y, l.color.z, l.cos_phi],
                        [l.atten[0], l.atten[1], l.atten[2], l.cos_theta],
                    ];
                    data[at..at + 64].copy_from_slice(bytemuck::cast_slice(&rows));
                }
            }
            if !data.is_empty() {
                r.queue.write_buffer(&inst.0, 0, &data);
            }
        }
        let pipes = self.pipes_for(r, target.samples());
        let ring = self.instances.borrow();
        let inst = &ring.0[ring.1];
        let sections = |pass: &mut wgpu::RenderPass<'_>, kinds: &[(MaterialBlend, &wgpu::RenderPipeline)]| {
            for &(blend, pipeline) in kinds {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(3, r.shadow_maps().bind(), &[]);
                for (i, (mesh, world, light)) in meshes.iter().enumerate() {
                    pass.set_bind_group(2, &inst.1, &[(i as u64 * STRIDE) as u32]);
                    // A faded actor (a wall under Lumos) is all blended: its sections go with the alpha ones.
                    let faded = light.fade > 0.0;
                    for (k, d) in mesh.draws.iter().enumerate() {
                        let wanted = if faded {
                            blend == MaterialBlend::Alpha
                        } else {
                            (d.blend == MaterialBlend::Cutout && blend == MaterialBlend::Opaque) || d.blend == blend
                        };
                        if !wanted {
                            continue;
                        }
                        if blend == MaterialBlend::Opaque {
                            let mirrored = (*world * mesh.local).determinant() < 0.0;
                            pass.set_pipeline(if d.one_sided { &pipes.opaque_front[mirrored as usize] } else { pipeline });
                        }
                        pass.set_bind_group(1, &d.bind, &[]);
                        match (&posed_buffer, posed_parts[i][k]) {
                            (Some(buffer), Some((start, size))) => pass.set_vertex_buffer(0, buffer.slice(start..start + size)),
                            _ => pass.set_vertex_buffer(0, d.vertices.slice(..)),
                        }
                        pass.set_index_buffer(d.indices.slice(..), wgpu::IndexFormat::Uint32);
                        pass.draw_indexed(0..d.count, 0, 0..1);
                        ACTOR_DRAWS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                    }
                }
            }
        };
        // The characters' shadow: the light's matrix goes to the caster pass and, with the settings, to the world shader (zero
        // strength when there is none this frame, which makes the shader skip it).
        let maps = r.shadow_maps();
        let cfg = self.actor_shadow.borrow().clone().filter(|c| crate::quality::actor_shadows() && c.strength > 0.0 && c.casters.iter().any(|&i| i < meshes.len()));
        let light_vp = cfg.as_ref().map(|c| {
            let (vp, uniform) = self.actor_shadow_light(r, c, meshes);
            maps.write_actor_uniform(&r.queue, bytemuck::cast_slice(&uniform));
            let slot = crate::gpu::next_slot(self.caster_slot.get());
            self.caster_slot.set(slot);
            for (i, m) in vp.iter().enumerate() {
                r.queue.write_buffer(&self.casters[slot].0, i as u64 * 256, bytemuck::cast_slice(&m.to_cols_array()));
            }
            vp
        });
        if light_vp.is_none() {
            maps.write_actor_uniform(&r.queue, bytemuck::cast_slice(&[0.0f32; 64]));
        }
        let casters = |enc: &mut wgpu::CommandEncoder| {
            let Some(cfg) = cfg.as_ref().filter(|_| light_vp.is_some()) else { return };
            // One depth pass per nested map, each with its own light matrix (at its 256-byte slot of the caster buffer).
            for cascade in 0..light_vp.as_ref().map_or(0, |v| v.len()) {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("character shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &maps.actor_layers[cascade],
                    depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
            });
            pass.set_pipeline(&self.caster_pipeline);
            pass.set_bind_group(0, &self.casters[self.caster_slot.get()].1, &[(cascade * 256) as u32]);
            for &i in &cfg.casters {
                let Some((mesh, _, light)) = meshes.get(i) else { continue };
                if light.fade > 0.0 {
                    continue;
                }
                pass.set_bind_group(2, &inst.1, &[(i as u64 * STRIDE) as u32]);
                for (k, d) in mesh.draws.iter().enumerate() {
                    if !matches!(d.blend, MaterialBlend::Opaque | MaterialBlend::Cutout) {
                        continue;
                    }
                    pass.set_bind_group(1, &d.bind, &[]);
                    match (&posed_buffer, posed_parts[i][k]) {
                        (Some(buffer), Some((start, size))) => pass.set_vertex_buffer(0, buffer.slice(start..start + size)),
                        _ => pass.set_vertex_buffer(0, d.vertices.slice(..)),
                    }
                    pass.set_index_buffer(d.indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..d.count, 0, 0..1);
                }
            }
            }
        };
        r.draw_target(
            scene,
            camera,
            target,
            aspect,
            soft,
            casters,
            // Opaque and cut-out sections go before the scene's blended surfaces, which test against their depth...
            |pass, _| sections(pass, &[(MaterialBlend::Opaque, &pipes.opaque)]),
            // ...and the blended and added ones, then the particles, after them.
            |pass, samples| {
                if self.shadow_count.get() > 0 {
                    pass.set_pipeline(&pipes.blob);
                    pass.set_vertex_buffer(0, self.shadow_buffers[self.shadow_slot.get()].slice(..));
                    pass.draw(0..4, 0..self.shadow_count.get());
                }
                sections(pass, &[(MaterialBlend::Alpha, &pipes.alpha), (MaterialBlend::Additive, &pipes.additive)]);
                if let Some((renderer, frame)) = particles.filter(|_| !soft) {
                    renderer.draw(r, pass, frame, samples);
                }
            },
            // Soft particles: a pass of their own over the finished picture, reading the scene's depth.
            |enc, globals| {
                if let Some((renderer, frame)) = particles.filter(|_| soft) {
                    renderer.draw_soft(r, enc, globals, frame, target);
                }
            },
        )
    }
}
