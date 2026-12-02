//! Shadows of the moving lights (a wand's glow, spells): the level's opaque geometry seen from a light into a depth cube map
//! (six faces, one draw each from one buffer holding the whole level), which the world shader compares surface points with.
//! A light that has not moved since its map was made keeps it.

use std::cell::RefCell;

use glam::{Mat4, Vec3};
use wgpu::util::DeviceExt;

use crate::gpu::{MovingLight, DEPTH_FORMAT};

/// How many moving lights get shadows (the nearest ones).
pub const MAX_SHADOW_LIGHTS: usize = 2;

/// The near plane of the light's cube faces; the shader's `shadow_visibility` uses the same.
const NEAR: f32 = 2.0;

const SHADER: &str = r#"
struct Face { view_proj: mat4x4<f32> };
@group(0) @binding(0) var<uniform> face: Face;
@vertex fn vs(@location(0) position: vec3<f32>) -> @builtin(position) vec4<f32> {
    return face.view_proj * vec4<f32>(position, 1.0);
}
"#;

/// Where each cube face looks and which way is up on its image, in the order of the cube map's layers (+x, -x, +y, -y, +z, -z).
const FACES: [(Vec3, Vec3); 6] = [
    (Vec3::X, Vec3::Y),
    (Vec3::NEG_X, Vec3::Y),
    (Vec3::Y, Vec3::NEG_Z),
    (Vec3::NEG_Y, Vec3::Z),
    (Vec3::Z, Vec3::Y),
    (Vec3::NEG_Z, Vec3::Y),
];

/// The level's opaque triangles, positions only, in one buffer.
pub struct ShadowGeom {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    count: u32,
}

impl ShadowGeom {
    pub fn new(device: &wgpu::Device, positions: &[[f32; 3]], indices: &[u32]) -> Option<ShadowGeom> {
        if indices.is_empty() {
            return None;
        }
        Some(ShadowGeom {
            vertices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("shadow geometry"), contents: bytemuck::cast_slice(positions), usage: wgpu::BufferUsages::VERTEX }),
            indices: device.create_buffer_init(&wgpu::util::BufferInitDescriptor { label: Some("shadow geometry"), contents: bytemuck::cast_slice(indices), usage: wgpu::BufferUsages::INDEX }),
            count: indices.len() as u32,
        })
    }
}

/// WGSL shared by every shader that receives the characters' shadow (the world's and the dynamic actors'): the comparison
/// sampler, the map and its uniform at bindings 2-4 of group `GROUP`, and `actor_shadow_term`. Use `actor_shadow_wgsl(group)`.
const ACTOR_SHADOW_WGSL: &str = r#"
@group(GROUP) @binding(2) var shadow_samp: sampler_comparison;
// The characters' shadow: nested orthographic depth maps (one layer each, the first the finest) from their strongest light.
// view_proj = each map's matrix; a = strength (0: none this frame), 1 / map size, depth bias in units, how many maps are in use;
// b = direction to the light, and in w 1 when the taps may stop early (the low tier); c = half the width in units each map covers; d = the depth range in units of each map; all and
// casters = where the casters lie across the light, as circles in the first map's clip units (x, y the centre, z the radius
// squared, wide enough for the blur): `all` holds every caster, `casters` one each (or a group each; unused ones are zero).
// The shader reads every field with a fixed index: an index that varies per pixel makes some GPUs fetch the uniform from
// memory each time (on an Intel GPU a loop over the circles cost eight times what the same tests written out do).
struct ActorShadow { view_proj: array<mat4x4<f32>, 3>, a: vec4<f32>, b: vec4<f32>, c: vec4<f32>, d: vec4<f32>, all: vec4<f32>, casters: array<vec4<f32>, CIRCLES> };
@group(GROUP) @binding(3) var actor_map: texture_depth_2d_array;
@group(GROUP) @binding(4) var<uniform> actor_shadow: ActorShadow;

// Where `world` (pushed `push` texels off its surface along `n`) falls in the map with matrix `view_proj` that is `half` units
// wide each way: x, y = its place in the map (0..1), z = its depth there, w = the map's texel in units.
fn actor_shadow_place(view_proj: mat4x4<f32>, half: f32, world: vec3<f32>, n: vec3<f32>, push: f32) -> vec4<f32> {
    let t = 2.0 * half * actor_shadow.a.y;
    let p = view_proj * vec4<f32>(world + n * (t * push), 1.0);
    return vec4<f32>(p.x * 0.5 + 0.5, 0.5 - p.y * 0.5, p.z, t);
}

// How far a place (`actor_shadow_place`) lies inside its map's square, as a share of the map (negative: outside).
fn actor_shadow_edge(s: vec4<f32>) -> f32 {
    return min(min(s.x, 1.0 - s.x), min(s.y, 1.0 - s.y));
}

// How much of the light a character's shadow leaves at `world` (1 none), for a surface with normal `n_in` (any side; the
// shader turns it to the light). Only a point that lies under a caster as the light sees it can be shadowed: every other
// point (most of the picture) is lit after one matrix and a circle test or a few, with no look at the maps. Under a caster,
// the finest map that holds the point (and its depth) is used; the last one fades out at its edge. Sixteen compare taps on a
// rotated disc whose radius grows with the receiver's distance past the casters (the maps are centred on them), so the
// shadow is sharp at the feet and soft further out; the sampler's own 2x2 comparison smooths each tap. `push` scales the
// offset along the normal that keeps a surface from shadowing itself, in texels (1.5 for the level; actors, whose normals
// are smooth, take more).
fn actor_shadow_term(world: vec3<f32>, n_in: vec3<f32>, frag: vec2<f32>, push: f32) -> f32 {
    let strength = actor_shadow.a.x;
    if (strength <= 0.0) { return 1.0; }
    // The nested maps share the light's view and differ only in scale and offset, so the first map's clip units place a point
    // across the light for all of them.
    let across = (actor_shadow.view_proj[0] * vec4<f32>(world, 1.0)).xy;
    let off = across - actor_shadow.all.xy;
    if (dot(off, off) >= actor_shadow.all.z) { return 1.0; }
    var under = false;
CIRCLE_TESTS
    if (!under) { return 1.0; }
    var n = n_in;
    let to_light = actor_shadow.b.xyz;
    if (dot(n, to_light) < 0.0) { n = -n; }
    let nl = dot(n, to_light);
    let count = max(i32(actor_shadow.a.w), 1);
    // The finest map that holds the point; the last in use when none does.
    var s = actor_shadow_place(actor_shadow.view_proj[0], actor_shadow.c.x, world, n, push);
    var cascade = 0;
    var range = actor_shadow.d.x;
    if (count > 1 && !(actor_shadow_edge(s) > 0.04 && s.z > 0.0 && s.z < 1.0)) {
        s = actor_shadow_place(actor_shadow.view_proj[1], actor_shadow.c.y, world, n, push);
        cascade = 1;
        range = actor_shadow.d.y;
        if (count > 2 && !(actor_shadow_edge(s) > 0.04 && s.z > 0.0 && s.z < 1.0)) {
            s = actor_shadow_place(actor_shadow.view_proj[2], actor_shadow.c.z, world, n, push);
            cascade = 2;
            range = actor_shadow.d.z;
        }
    }
    let uv = s.xy;
    let cz = s.z;
    let texel = s.w;
    let edge = actor_shadow_edge(s);
    if (edge <= 0.0 || cz <= 0.0 || cz >= 1.0) { return 1.0; }
    // The depth bias grows with the texel (a coarse map needs more).
    let recv = cz - actor_shadow.a.z * max(texel * 2.56, 1.0) / range;
    // Units past the casters' plane (the middle of the depth range) the receiver lies, and the blur it earns.
    let past = max((cz - 0.5) * range, 0.0);
    let radius = clamp((1.2 + past * 0.07) / texel, 1.5, 18.0) * actor_shadow.a.y;
    let noise = fract(52.9829189 * fract(dot(frag, vec2<f32>(0.06711056, 0.00583715))));
    let ang = noise * 6.2831853;
    // The disc turned by the pixel's angle and scaled to the blur: each tap's offset is this times its place on the spiral.
    let spin = mat2x2<f32>(cos(ang), sin(ang), -sin(ang), cos(ang)) * radius;
    // The four outermost taps first (a quarter turn apart on the rim). The low tier (b.w = 1) stops there where they agree
    // the disc is wholly lit or wholly shadowed (most of a character, and the ground under one away from the outline): a
    // thin shadow between them is lost, so the high tier always takes all sixteen.
    var vis = 0.0;
RIM
    if (actor_shadow.b.w < 0.5 || (vis > 0.001 && vis < 3.999)) {
INNER
        vis = vis / 16.0;
    } else {
        vis = vis / 4.0;
    }
    if (cascade == count - 1) { vis = mix(1.0, vis, smoothstep(0.0, 0.06, edge)); }
    return 1.0 - strength * smoothstep(0.0, 0.3, nl) * (1.0 - vis);
}
"#;

/// The shared receiver code with its bind group number filled in. The sixteen taps are written out with their places on the
/// sunflower spiral (even coverage of the disc: tap k at angle k times the golden angle, radius sqrt((k + 0.5) / 16)) as
/// numbers, so a pixel does no sine, cosine or root per tap.
pub fn actor_shadow_wgsl(group: u32) -> String {
    let taps = |range: std::ops::Range<i32>, indent: &str| -> String {
        range
            .map(|k| {
                let r = ((k as f64 + 0.5) / 16.0).sqrt();
                let t = k as f64 * 2.3999632;
                format!(
                    "{indent}vis = vis + textureSampleCompareLevel(actor_map, shadow_samp, uv + spin * vec2<f32>({:.7}, {:.7}), cascade, recv);\n",
                    t.cos() * r,
                    t.sin() * r
                )
            })
            .collect()
    };
    // One test per caster circle, with fixed indices (see `ActorShadow`); an unused circle (radius 0) takes no point.
    let tests: String = (0..MAX_CASTER_CIRCLES)
        .map(|j| format!("    let o{j} = across - actor_shadow.casters[{j}].xy;\n    under = under | (dot(o{j}, o{j}) < actor_shadow.casters[{j}].z);\n"))
        .collect();
    ACTOR_SHADOW_WGSL
        .replace("GROUP", &group.to_string())
        .replace("CIRCLES", &MAX_CASTER_CIRCLES.to_string())
        .replace("CIRCLE_TESTS\n", &tests)
        .replace("RIM\n", &taps(12..16, "    "))
        .replace("INNER\n", &taps(0..12, "        "))
}

/// The depth format of the characters' shadow map: 16 bits are plenty for its depth range (1200 units on the low tier, a
/// fiftieth of a unit a step) and halve what a phone's GPU writes out after the caster pass and reads back in the scene.
pub const ACTOR_SHADOW_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth16Unorm;

/// The most caster circles the receivers test (more casters are merged into fewer, bigger circles).
pub const MAX_CASTER_CIRCLES: usize = 8;

pub struct ShadowMaps {
    /// Group 2 of the world pipelines: the cube maps and their comparison sampler.
    pub layout: wgpu::BindGroupLayout,
    /// One view per face, `MAX_SHADOW_LIGHTS * 6` of them.
    faces: Vec<wgpu::TextureView>,
    face_buffers: Vec<wgpu::Buffer>,
    face_binds: Vec<wgpu::BindGroup>,
    pipeline: wgpu::RenderPipeline,
    /// What each slot's map was made for: the light's position and radius, and the scene it was made from.
    made: RefCell<[Option<(Vec3, f32, u64)>; MAX_SHADOW_LIGHTS]>,
    pub enabled: bool,
    /// The characters' shadow: one orthographic depth map of the pawns near the player seen from their strongest light.
    /// Rendered by `Dynamic` (which owns the skinned vertices), sampled by the world shader at group 2 binding 3, with the
    /// light's matrix and settings in the uniform at binding 4 (`ACTOR_UNIFORM_BYTES`; strength 0 means no shadow this frame).
    pub actor_layers: Vec<wgpu::TextureView>,
    /// One uniform and one bind group of the maps per ring slot (`crate::gpu::next_slot`): the uniform is rewritten every frame.
    actor_uniforms: Vec<wgpu::Buffer>,
    binds: Vec<wgpu::BindGroup>,
    slot: std::cell::Cell<usize>,
    pub actor_size: u32,
}

/// Bytes of the character shadow's uniform: three view-projections (one per nested map), then `a` (strength, 1 / map size,
/// depth bias in units, maps in use), `b` (direction to the light), `c` (half width in units of each map), `d` (depth range in
/// units of each map), the circle around all the casters and one circle per caster.
pub const ACTOR_UNIFORM_BYTES: u64 = 256 + 16 + 16 * MAX_CASTER_CIRCLES as u64;

/// Layers of the characters' shadow texture, the most nested maps there can be (the Low tier uses only the first).
pub const ACTOR_LAYERS: u32 = 3;

impl ShadowMaps {
    pub fn new(device: &wgpu::Device) -> ShadowMaps {
        let enabled = std::env::var("HP3_SHADOWS").map_or(true, |v| v != "0");
        let size: u32 = std::env::var("HP3_SHADOW_SIZE").ok().and_then(|v| v.parse().ok()).unwrap_or(256);
        let cube_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Depth,
                view_dimension: wgpu::TextureViewDimension::Cube,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow maps"),
            entries: &[
                cube_entry(0),
                cube_entry(1),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: wgpu::BufferSize::new(ACTOR_UNIFORM_BYTES) },
                    count: None,
                },
            ],
        });
        let actor_size: u32 = std::env::var("HP3_ACTOR_SHADOW_SIZE").ok().and_then(|v| v.parse().ok()).unwrap_or(2048);
        let actor_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("character shadow"),
            size: wgpu::Extent3d { width: actor_size, height: actor_size, depth_or_array_layers: ACTOR_LAYERS },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: ACTOR_SHADOW_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let actor_array = actor_tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2Array), ..Default::default() });
        let actor_layers: Vec<wgpu::TextureView> = (0..ACTOR_LAYERS)
            .map(|layer| actor_tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::D2), base_array_layer: layer, array_layer_count: Some(1), ..Default::default() }))
            .collect();
        let actor_uniforms: Vec<wgpu::Buffer> = (0..crate::gpu::RING)
            .map(|_| {
                device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("character shadow"),
                    contents: &[0u8; ACTOR_UNIFORM_BYTES as usize],
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                })
            })
            .collect();
        let mut cubes = Vec::new();
        let mut cube_views = Vec::new();
        let mut faces = Vec::new();
        for _ in 0..MAX_SHADOW_LIGHTS {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("shadow cube"),
                size: wgpu::Extent3d { width: size, height: size, depth_or_array_layers: 6 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            });
            cube_views.push(tex.create_view(&wgpu::TextureViewDescriptor { dimension: Some(wgpu::TextureViewDimension::Cube), ..Default::default() }));
            for face in 0..6 {
                faces.push(tex.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: face,
                    array_layer_count: Some(1),
                    ..Default::default()
                }));
            }
            cubes.push(tex);
        }
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });
        let binds: Vec<wgpu::BindGroup> = actor_uniforms
            .iter()
            .map(|actor_uniform| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("shadow maps"),
                    layout: &layout,
                    entries: &[
                        wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&cube_views[0]) },
                        wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&cube_views[1]) },
                        wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::Sampler(&sampler) },
                        wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&actor_array) },
                        wgpu::BindGroupEntry { binding: 4, resource: actor_uniform.as_entire_binding() },
                    ],
                })
            })
            .collect();
        let face_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow face"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer { ty: wgpu::BufferBindingType::Uniform, has_dynamic_offset: false, min_binding_size: None },
                count: None,
            }],
        });
        let mut face_buffers = Vec::new();
        let mut face_binds = Vec::new();
        for _ in 0..faces.len() {
            let buffer = device.create_buffer(&wgpu::BufferDescriptor { label: Some("shadow face"), size: 64, usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST, mapped_at_creation: false });
            face_binds.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: None,
                layout: &face_layout,
                entries: &[wgpu::BindGroupEntry { binding: 0, resource: buffer.as_entire_binding() }],
            }));
            face_buffers.push(buffer);
        }
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor { label: Some("shadow"), source: wgpu::ShaderSource::Wgsl(SHADER.into()) });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor { label: Some("shadow"), bind_group_layouts: &[&face_layout], push_constant_ranges: &[] });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("shadow"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("vs"),
                buffers: &[wgpu::VertexBufferLayout {
                    array_stride: 12,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                }],
                compilation_options: Default::default(),
            },
            fragment: None,
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: true,
                depth_compare: wgpu::CompareFunction::Less,
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: Default::default(),
            multiview: None,
            cache: None,
        });
        ShadowMaps { layout, binds, slot: std::cell::Cell::new(0), faces, face_buffers, face_binds, pipeline, made: RefCell::new([None; MAX_SHADOW_LIGHTS]), enabled, actor_layers, actor_uniforms, actor_size }
    }

    /// The maps' bind group, with the characters' shadow uniform last written (`write_actor_uniform`).
    pub fn bind(&self) -> &wgpu::BindGroup {
        &self.binds[self.slot.get()]
    }

    /// This frame's uniform of the characters' shadow (`ACTOR_UNIFORM_BYTES`); `bind` is the group that reads it from now on.
    pub fn write_actor_uniform(&self, queue: &wgpu::Queue, data: &[u8]) {
        let slot = crate::gpu::next_slot(self.slot.get());
        self.slot.set(slot);
        queue.write_buffer(&self.actor_uniforms[slot], 0, data);
    }

    /// Makes the cube maps of `lights` (the lights that have a slot, in slot order) from `geom`, unless a slot's map is already
    /// that of the same light in the same place from the same scene.
    pub fn render(&self, queue: &wgpu::Queue, enc: &mut wgpu::CommandEncoder, geom: &ShadowGeom, scene: u64, lights: &[MovingLight]) {
        let mut made = self.made.borrow_mut();
        for (slot, light) in lights.iter().enumerate().take(MAX_SHADOW_LIGHTS) {
            if made[slot] == Some((light.position, light.radius, scene)) {
                continue;
            }
            made[slot] = Some((light.position, light.radius, scene));
            let projection = Mat4::perspective_lh(std::f32::consts::FRAC_PI_2, 1.0, NEAR, light.radius.max(NEAR + 1.0));
            for (face, (forward, up)) in FACES.iter().enumerate() {
                let index = slot * 6 + face;
                let matrix = projection * Mat4::look_to_lh(light.position, *forward, *up);
                queue.write_buffer(&self.face_buffers[index], 0, bytemuck::cast_slice(&matrix.to_cols_array()));
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("shadow"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.faces[index],
                        depth_ops: Some(wgpu::Operations { load: wgpu::LoadOp::Clear(1.0), store: wgpu::StoreOp::Store }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                });
                pass.set_pipeline(&self.pipeline);
                pass.set_bind_group(0, &self.face_binds[index], &[]);
                pass.set_vertex_buffer(0, geom.vertices.slice(..));
                pass.set_index_buffer(geom.indices.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..geom.count, 0, 0..1);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use naga::back::glsl;

    /// The shaders that receive the characters' shadow (the level's and the actors') pass validation and translate, every entry
    /// point, to the GLSL ES that OpenGL ES phones and WebGL2 run: 3.0 (bindings set by name) and 3.2 (bindings in the
    /// source), with and without the shadow-lod extension, as wgpu's OpenGL backend asks for them.
    #[test]
    fn receivers_translate_to_gles() {
        for (name, src) in [("scene", crate::gpu::scene_wgsl()), ("dynamic", crate::dynamic::dynamic_wgsl())] {
            let module = naga::front::wgsl::parse_str(&src).unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&src)));
            let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::default())
                .validate(&module)
                .unwrap_or_else(|e| panic!("{name}: {e:?}"));
            // A slot per binding, counted per kind the way wgpu's OpenGL backend does.
            let mut binding_map = glsl::BindingMap::default();
            let (mut textures, mut samplers, mut buffers) = (0u8, 0u8, 0u8);
            for (_, var) in module.global_variables.iter() {
                let Some(b) = var.binding.clone() else { continue };
                let counter = match module.types[var.ty].inner {
                    naga::TypeInner::Image { .. } => &mut textures,
                    naga::TypeInner::Sampler { .. } => &mut samplers,
                    _ => &mut buffers,
                };
                binding_map.insert(b, *counter);
                *counter += 1;
            }
            for ep in &module.entry_points {
                for version in [300u16, 320] {
                    for shadow_lod in [false, true] {
                        let mut flags = glsl::WriterFlags::ADJUST_COORDINATE_SPACE | glsl::WriterFlags::FORCE_POINT_SIZE;
                        flags.set(glsl::WriterFlags::TEXTURE_SHADOW_LOD, shadow_lod);
                        let options = glsl::Options {
                            version: glsl::Version::Embedded { version, is_webgl: false },
                            writer_flags: flags,
                            binding_map: binding_map.clone(),
                            zero_initialize_workgroup_memory: true,
                        };
                        let pipeline = glsl::PipelineOptions { shader_stage: ep.stage, entry_point: ep.name.clone(), multiview: None };
                        let mut out = String::new();
                        glsl::Writer::new(&mut out, &module, &info, &options, &pipeline, Default::default())
                            .and_then(|mut w| w.write())
                            .unwrap_or_else(|e| panic!("{name} {} as GLSL ES {version} (shadow lod {shadow_lod}): {e}", ep.name));
                    }
                }
            }
        }
    }

    /// The written-out taps lie on the unit disc, one per place of the sunflower spiral, the same sixteen the shader used to
    /// work out per pixel.
    #[test]
    fn taps_are_the_spiral() {
        let src = super::actor_shadow_wgsl(2);
        let taps: Vec<(f64, f64)> = src
            .lines()
            .filter_map(|l| l.split("spin * vec2<f32>(").nth(1))
            .map(|rest| {
                let inner = rest.split(')').next().unwrap();
                let (x, y) = inner.split_once(", ").unwrap();
                (x.parse().unwrap(), y.parse().unwrap())
            })
            .collect();
        assert_eq!(taps.len(), 16);
        for k in 0..16 {
            let r = ((k as f64 + 0.5) / 16.0).sqrt();
            let t = k as f64 * 2.3999632;
            assert!(taps.iter().any(|&(x, y)| (x - t.cos() * r).abs() < 1e-6 && (y - t.sin() * r).abs() < 1e-6), "tap {k} missing");
        }
    }
}
