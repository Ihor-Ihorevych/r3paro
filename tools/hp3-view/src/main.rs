//! `hp3-view`: headless renders to PNG.
//!
//! - `shot <HP3 folder> <map> <out.png> [x,y,z,pitch,yaw]`: the level's static geometry, from the first
//!   player start unless a camera is given.
//! - `play <HP3 folder> <map> <out.png> [ticks]`: loads the level into the world, runs it, and renders the
//!   static geometry plus the live actors from behind the player's pawn. `HP3_BENCH=<frames>` first times the GPU's frame
//!   with the characters' shadow off and on (`WGPU_POWER_PREF=low` picks an integrated GPU, nearer a phone's; `HP3_SIZE`,
//!   `HP3_SHADOW_QUALITY`, `HP3_AA` and `HP3_BACKEND` as in the game).

use std::path::Path;
use std::process::ExitCode;

use glam::Vec3;
use hp3_assets::loader::Loader;
use hp3_package::PackageSet;
use hp3_render::dynamic::Dynamic;
use hp3_render::gpu::Renderer;
use hp3_render::scene::{self, Camera};
use hp3_script::{ClassDb, Value, Vm};

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let r = match args.first().map(String::as_str) {
        Some("shot") if args.len() >= 4 => shot(Path::new(&args[1]), &args[2], Path::new(&args[3]), args.get(4).map(String::as_str)),
        Some("pose") if args.len() >= 5 => pose(
            Path::new(&args[1]),
            &args[2],
            &args[3],
            Path::new(&args[4]),
            args.get(5).map(String::as_str),
            args.get(6).and_then(|f| f.parse().ok()).unwrap_or(0.0),
        ),
        Some("vpose") if args.len() >= 5 => vpose(
            Path::new(&args[1]),
            &args[2],
            &args[3],
            Path::new(&args[4]),
            args.get(5).map(String::as_str),
            args.get(6).and_then(|f| f.parse().ok()).unwrap_or(0.0),
        ),
        // `bik <file.bik> <frame> <out.png>`: one frame of a Bink video, to compare with another decoder.
        Some("bik") if args.len() >= 4 => (|| {
            let data = std::fs::read(&args[1])?;
            let mut v = hp3_movie::BinkVideo::new(data).map_err(|e| e.0)?;
            eprintln!("{}x{}, {} frames, {:.2} fps", v.width, v.height, v.frames, v.fps);
            let frame: u32 = args[2].parse()?;
            let (w, h) = (v.width, v.height);
            let rgba = v.frame_rgba(frame).ok_or("frame does not decode")?.to_vec();
            write_png(Path::new(&args[3]), w, h, &rgba)
        })(),
        Some("tex") if args.len() >= 5 => tex(Path::new(&args[1]), &args[2], &args[3], Path::new(&args[4])),
        Some("play") if args.len() >= 4 => play(Path::new(&args[1]), &args[2], Path::new(&args[3]), args.get(4).and_then(|t| t.parse().ok()).unwrap_or(60)),
        _ => {
            eprintln!("usage: hp3-view shot <HP3 folder> <map> <out.png> [x,y,z,pitch,yaw]\n       hp3-view play <HP3 folder> <map> <out.png> [ticks]");
            return ExitCode::from(2);
        }
    };
    match r {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn write_png(out: &Path, w: u32, h: u32, rgba: &[u8]) -> Result<(), Box<dyn std::error::Error>> {
    let mut enc = png::Encoder::new(std::io::BufWriter::new(std::fs::File::create(out)?), w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(rgba)?;
    eprintln!("wrote {}", out.display());
    Ok(())
}

fn shot(root: &Path, map: &str, out: &Path, cam: Option<&str>) -> Result<(), Box<dyn std::error::Error>> {
    let set = PackageSet::open(root)?;
    let loader = Loader::new(&set);
    let pkg = set.get(map)?;
    let t = std::time::Instant::now();
    let scene = scene::build(&loader, &pkg);
    eprintln!(
        "scene: {} batches, {} textures, {:?}, {} player starts, built in {:?}",
        scene.batches.len(),
        scene.images.len(),
        scene.stats,
        scene.player_starts.len(),
        t.elapsed()
    );
    let camera = match cam {
        Some(s) => {
            let v: Vec<f32> = s.split(',').map(|x| x.trim().parse()).collect::<Result<_, _>>()?;
            if v.len() != 5 {
                return Err("camera is x,y,z,pitch,yaw".into());
            }
            Camera { position: Vec3::new(v[0], v[1], v[2]), rotation: [v[3] as i32, v[4] as i32, 0], fov_degrees: 90.0 }
        }
        None => {
            let (p, r) = scene.player_starts.first().copied().ok_or("map has no player start; give a camera")?;
            Camera { position: p + Vec3::Z * 40.0, rotation: [r[0], r[1], 0], fov_degrees: 90.0 }
        }
    };
    let renderer = Renderer::new_headless()?;
    eprintln!("GPU: {}", renderer.adapter_info);
    let (w, h) = (1280, 720);
    let rgba = renderer.render_to_rgba(&scene, &camera, w, h);
    write_png(out, w, h, &rgba)
}

/// Renders one skeletal mesh posed at `frame` of a sequence of its default animation set.
fn pose(root: &Path, package: &str, mesh: &str, out: &Path, seq: Option<&str>, frame: f32) -> Result<(), Box<dyn std::error::Error>> {
    use hp3_assets::Asset;
    let set = PackageSet::open(root)?;
    let loader = Loader::new(&set);
    let pkg = set.get(package)?;
    let mi = pkg.find_export_path(&format!("{mesh}@SkeletalMesh")).ok_or("no such skeletal mesh")?;
    let asset = loader.asset(&pkg, mi).ok_or("mesh does not decode")?;
    let Asset::SkeletalMesh(m) = &*asset else { return Err("not a skeletal mesh".into()) };
    let skel = hp3_anim::Skeleton::from_mesh(m, &pkg);
    let anim = set.resolve(&pkg, m.default_anim).and_then(|(ap, ai)| match loader.asset(&ap, ai).as_deref() {
        Some(Asset::MeshAnimation(a)) => Some(hp3_anim::AnimSet::new((**a).clone(), &ap)),
        _ => None,
    });
    // HP3_LIST_SEQS=1: every sequence of the mesh's animation set, in order, with its frame count.
    if let (Some(_), Some(set)) = (std::env::var_os("HP3_LIST_SEQS"), &anim) {
        for (i, s) in set.sequences.iter().enumerate() {
            println!("seq {i} {} frames {} rate {}", s.name, s.frames, s.rate);
        }
    }
    // HP3_FACE_POSES=1: what each two-frame pose sequence (a viseme, an expression, a brow) does to the face bones, frame 1 against frame 0.
    if let (Some(_), Some(set)) = (std::env::var_os("HP3_FACE_POSES"), &anim) {
        let map = set.bone_map(&skel);
        for (si, s) in set.sequences.iter().enumerate().filter(|(_, s)| s.frames == 2) {
            let a = hp3_anim::bones(&skel, Some((set, &map)), Some(si), 0.0);
            let b = hp3_anim::bones(&skel, Some((set, &map)), Some(si), 1.0);
            let mut line = format!("pose {:14}", s.name);
            for bone in 16..skel.len().min(40) {
                let (qa, qb) = (glam::Quat::from_mat4(&a[bone]), glam::Quat::from_mat4(&b[bone]));
                let ang = qa.angle_between(qb).to_degrees();
                let d = b[bone].w_axis.truncate() - a[bone].w_axis.truncate();
                if ang > 1.0 || d.length() > 0.15 {
                    line += &format!(" | {} r{:.0} d({:.1},{:.1},{:.1})", skel.names[bone].trim_start_matches("body__"), ang, d.x, d.y, d.z);
                }
            }
            println!("{line}");
        }
    }
    // HP3_FACE_REF=1: the same poses against the skeleton's rest pose (frame 0 and frame 1 each).
    if let (Some(_), Some(set)) = (std::env::var_os("HP3_FACE_REF"), &anim) {
        let map = set.bone_map(&skel);
        let rest = hp3_anim::bones(&skel, Some((set, &map)), None, 0.0);
        for (si, s) in set.sequences.iter().enumerate().filter(|(_, s)| s.frames == 2) {
            let a = hp3_anim::bones(&skel, Some((set, &map)), Some(si), 0.0);
            let b = hp3_anim::bones(&skel, Some((set, &map)), Some(si), 1.0);
            let mut line = format!("ref {:14}", s.name);
            for bone in [18usize, 21, 22, 24, 25] {
                let q = |m: &glam::Mat4| glam::Quat::from_mat4(m);
                line += &format!(" | {} f0 {:.0} f1 {:.0}", skel.names[bone].trim_start_matches("body__"), q(&rest[bone]).angle_between(q(&a[bone])).to_degrees(), q(&rest[bone]).angle_between(q(&b[bone])).to_degrees());
            }
            println!("{line}");
        }
    }
    // HP3_PROBE_SEQ=<sequence>: how far a few bones travel over the sequence (root motion and sway).
    if let (Ok(name), Some(set)) = (std::env::var("HP3_PROBE_SEQ"), &anim)
        && let Some(seq) = set.find(&name)
    {
        let map = set.bone_map(&skel);
        let frames = set.sequences[seq].frames;
        println!("{name}: {frames} frames at {} per second", set.sequences[seq].rate);
        for bone in 0..skel.len().min(6) {
            let (mut lo, mut hi) = (glam::Vec3::splat(f32::MAX), glam::Vec3::splat(f32::MIN));
            for f in 0..frames {
                let m = hp3_anim::bones(&skel, Some((set, &map)), Some(seq), f as f32)[bone];
                let p = m.w_axis.truncate();
                lo = lo.min(p);
                hi = hi.max(p);
            }
            println!("  bone {bone} {:20} travels x {:.1} y {:.1} z {:.1}", skel.names[bone], hi.x - lo.x, hi.y - lo.y, hi.z - lo.z);
            if let Some(ab) = map[bone] {
                println!("    track: {}", set.describe_track(seq, ab));
            }
        }
    }
    if std::env::var_os("HP3_PROBE_SKIN").is_some() {
        for (i, b) in m.ref_skeleton.iter().enumerate() {
            println!("ref bone {i} {} parent {} children {} pos ({:.1},{:.1},{:.1}) orient ({:.3},{:.3},{:.3},{:.3})", skel.names[i], b.parent, b.num_children, b.position.x, b.position.y, b.position.z, b.orientation.x, b.orientation.y, b.orientation.z, b.orientation.w);
        }
        for bone in 0..skel.len() {
            let (mut lo, mut hi, mut n) = (glam::Vec3::splat(f32::MAX), glam::Vec3::splat(f32::MIN), 0);
            for inf in m.influences.iter().filter(|i| i.bone as usize == bone && i.weight > 0.5) {
                if let Some(p) = m.points.get(inf.vertex as usize) {
                    let v = glam::Vec3::new(p.x, p.y, p.z);
                    lo = lo.min(v);
                    hi = hi.max(v);
                    n += 1;
                }
            }
            println!("skin bone {bone} {}: {n} points lo ({:.1},{:.1},{:.1}) hi ({:.1},{:.1},{:.1})", skel.names[bone], lo.x, lo.y, lo.z, hi.x, hi.y, hi.z);
        }
    }
    // The mesh's vertical extent around its origin in actor space (reference pose).
    {
        let to_actor = hp3_anim::mesh_to_actor(m);
        let zs: Vec<f32> = m.points.iter().map(|p| to_actor.transform_point3(glam::Vec3::new(p.x, p.y, p.z)).z).collect();
        let (lo, hi) = zs.iter().fold((f32::MAX, f32::MIN), |(a, b), &z| (a.min(z), b.max(z)));
        println!("mesh {mesh}: reference pose z from {lo:.1} to {hi:.1} (origin at 0)");
        let h = &m.header;
        let raw: Vec<f32> = m.points.iter().map(|p| p.z).collect();
        let (rlo, rhi) = raw.iter().fold((f32::MAX, f32::MIN), |(a, b), &z| (a.min(z), b.max(z)));
        println!(
            "  header: mesh_origin ({:.1}, {:.1}, {:.1}) rot_origin {:?} scale ({:.2}, {:.2}, {:.2}); raw point z {rlo:.1}..{rhi:.1}",
            h.mesh_origin.x, h.mesh_origin.y, h.mesh_origin.z, h.rot_origin, h.mesh_scale.x, h.mesh_scale.y, h.mesh_scale.z
        );
    }
    let (points, label) = match &anim {
        Some(set_) => {
            let map = set_.bone_map(&skel);
            eprintln!("{} bones, {} mapped; {} sequences: {}", skel.len(), map.iter().flatten().count(), set_.sequences.len(),
                set_.sequences.iter().map(|s| format!("{}({})", s.name, s.frames)).collect::<Vec<_>>().join(" "));
            let si = seq.and_then(|s| set_.find(s));
            let skin = hp3_anim::pose(&skel, Some((set_, &map)), si, frame);
            (hp3_anim::skin_points(m, &skin), format!("{seq:?} frame {frame}"))
        }
        None => (hp3_anim::skin_points(m, &hp3_anim::pose(&skel, None, None, 0.0)), "reference".into()),
    };
    eprintln!("posing {label}");
    {
        let to_actor = hp3_anim::mesh_to_actor(m);
        let zs: Vec<f32> = points.iter().map(|p| to_actor.transform_point3(glam::Vec3::new(p.x, p.y, p.z)).z).collect();
        let (lo, hi) = zs.iter().fold((f32::MAX, f32::MIN), |(a, b), &z| (a.min(z), b.max(z)));
        println!("posed {label}: vertex z from {lo:.1} to {hi:.1} (origin at 0)");
    }
    let geom = hp3_render::meshes::build_posed(&loader, &pkg, mi, &[], Some(&points)).ok_or("no geometry")?;
    if std::env::var_os("HP3_POSE_DEBUG").is_some() {
        for (i, b) in geom.batches.iter().enumerate() {
            eprintln!("batch {i}: {} triangles, texture {:?}", b.indices.len() / 3, b.texture);
        }
        eprintln!("mesh materials (flags, texture index): {:?}", m.header.materials);
        for (i, t) in m.header.textures.iter().enumerate() {
            let path = set.resolve(&pkg, *t).map(|(p, x)| format!("{} ({})", p.ref_path(hp3_package::ObjRef::from_export(x)), p.export_class_name(x)));
            eprintln!("material {i}: {path:?}");
        }
    }
    let renderer = Renderer::new_headless()?;
    let dynamic = Dynamic::new(&renderer);
    let images = |k: &hp3_assets::loader::ObjKey| loader.image(&set.get(&k.0).ok()?, k.1);
    let gpu = dynamic.upload(&renderer, &geom, &images);
    let gpu_scene = renderer.upload_scene(&scene::Scene::default());
    let camera = Camera { position: Vec3::new(180.0, 0.0, 10.0), rotation: [0, 32768, 0], fov_degrees: 70.0 };
    let (w, h) = (800, 800);
    let refs = [(&gpu, glam::Mat4::IDENTITY, hp3_render::dynamic::ActorLight { ambient: glam::Vec3::splat(0.5), lights: Vec::new(), fade: 0.0 })];
    let rgba = renderer.render_frame_to_rgba(w, h, |c, d| dynamic.draw(&renderer, &gpu_scene, &refs, &camera, c, d, 1.0));
    write_png(out, w, h, &rgba)
}

/// `vpose <HP3 folder> <package> <mesh> <out.png> [sequence] [frame]`: a vertex-animated mesh (HGame's DogSirius, McGonaCat...) at a
/// frame of one of its sequences (the first frame of the mesh without one). Lists the sequences on stderr.
fn vpose(root: &Path, package: &str, mesh: &str, out: &Path, seq: Option<&str>, frame: f32) -> Result<(), Box<dyn std::error::Error>> {
    use hp3_assets::Asset;
    let set = PackageSet::open(root)?;
    let loader = Loader::new(&set);
    let pkg = set.get(package)?;
    let mi = pkg.find_export_path(&format!("{mesh}@VertMesh")).ok_or("no such vertex mesh")?;
    let asset = loader.asset(&pkg, mi).ok_or("mesh does not decode")?;
    let Asset::VertMesh(m) = &*asset else { return Err("not a vertex mesh".into()) };
    let names: Vec<String> = m.sequences.iter().map(|s| format!("{}({})", pkg.name(s.name), s.num_frames)).collect();
    eprintln!("{} vertices, {} frames, {} sequences: {}", m.header.vertex_count, m.anim_frames, names.len(), names.join(" "));
    let si = seq.and_then(|s| m.sequences.iter().position(|q| pkg.name(q.name).eq_ignore_ascii_case(s)));
    let points: Vec<glam::Vec3> = match si {
        Some(i) => m.sequence_points(i, frame),
        None => m.frame_points(0),
    }
    .into_iter()
    .map(glam::Vec3::from)
    .collect();
    eprintln!("posing {seq:?} frame {frame} ({} points)", points.len());
    let mut geom = hp3_render::meshes::build_posed(&loader, &pkg, mi, &[], Some(&points)).ok_or("no geometry")?;
    for (i, t) in m.header.textures.iter().enumerate() {
        let path = set.resolve(&pkg, *t).map(|(p, x)| format!("{} ({})", p.ref_path(hp3_package::ObjRef::from_export(x)), p.export_class_name(x)));
        eprintln!("texture {i}: ref {t:?} -> {path:?}");
    }
    eprintln!("materials (flags, texture index): {:?}; batches: {:?}", m.header.materials, geom.batches.iter().map(|b| (b.indices.len() / 3, b.texture.is_some())).collect::<Vec<_>>());
    let renderer = Renderer::new_headless()?;
    let dynamic = Dynamic::new(&renderer);
    let images = |k: &hp3_assets::loader::ObjKey| loader.image(&set.get(&k.0).ok()?, k.1);
    // HP3_MOVIE=<file.bik>: the mesh's skin is that video, at the same share of the way through as the animation.
    let movie = std::env::var("HP3_MOVIE").ok().and_then(|file| {
        let mut video = hp3_movie::BinkVideo::new(std::fs::read(&file).ok()?).ok()?;
        let progress = si.and_then(|i| m.sequences.get(i)).map_or(0.0, |q| (frame / q.num_frames.max(1) as f32).clamp(0.0, 1.0));
        let want = (progress * (video.frames - 1) as f32).round() as u32;
        eprintln!("video frame {want} of {}", video.frames);
        let (w, h) = (video.width, video.height);
        let rgba = video.frame_rgba(want)?.to_vec();
        Some(renderer.dynamic_texture(w, h, &rgba))
    });
    if movie.is_some() {
        for b in &mut geom.batches {
            b.placeholder = true;
        }
    }
    let gpu = dynamic.upload_with_movie(&renderer, &geom, &images, movie.as_ref().map(|t| &t.view));
    let gpu_scene = renderer.upload_scene(&scene::Scene::default());
    let camera = Camera { position: Vec3::new(180.0, 0.0, 10.0), rotation: [0, 32768, 0], fov_degrees: 70.0 };
    let (w, h) = (800, 800);
    let refs = [(&gpu, glam::Mat4::IDENTITY, hp3_render::dynamic::ActorLight { ambient: glam::Vec3::splat(0.5), lights: Vec::new(), fade: 0.0 })];
    let rgba = renderer.render_frame_to_rgba(w, h, |c, d| dynamic.draw(&renderer, &gpu_scene, &refs, &camera, c, d, 1.0));
    write_png(out, w, h, &rgba)
}

fn play(root: &Path, map: &str, out: &Path, ticks: u32) -> Result<(), Box<dyn std::error::Error>> {
    hp3_render::ao::set_cache_dir(root.join("hp3-cache").join("ao"));
    let set = PackageSet::open(root)?;
    let loader = Loader::new(&set);
    let mut pkg = set.get(map)?;
    let mut db = ClassDb::new(&set);
    db.load_all_classes();
    let mut vm = Vm::new(db);
    hp3_world::load(&mut vm, &pkg, hp3_core::Config::load(root))?;
    if let Ok(keys) = std::env::var("HP3_HOLD") {
        for k in keys.split(',') {
            hp3_world::world(&mut vm).input.key_down(k.trim());
        }
    }
    // HP3_TRIGGER=<tag> triggers the actors with that tag at tick HP3_TRIGGER_AT (default 60).
    let trigger_at: u32 = std::env::var("HP3_TRIGGER_AT").ok().and_then(|v| v.parse().ok()).unwrap_or(60);
    if std::env::var_os("HP3_PAWN_NAME").is_some() && let Some(p) = hp3_world::world(&mut vm).player.and_then(|pc| hp3_world::get(&mut vm, pc, "Pawn").as_obj()) { eprintln!("pawn {}", hp3_script::natives::object_path(&vm, p)); }
    for frame in 0..ticks {
        if frame == trigger_at
            && let Ok(tag) = std::env::var("HP3_TRIGGER")
        {
            let n = vm.db.names.intern(&tag);
            let pawn = hp3_world::world(&mut vm).player.and_then(|pc| hp3_world::get(&mut vm, pc, "Pawn").as_obj());
            let actors = hp3_world::world(&mut vm).actors.clone();
            for a in actors {
                if hp3_world::get(&mut vm, a, "Tag").as_name() == n {
                    hp3_world::fire(&mut vm, a, "Trigger", &mut [Value::Object(pawn), Value::Object(pawn)]);
                }
            }
        }
        // HP3_TRIGGERS=<tag>@<tick>,...: more tags to trigger, each at its own tick.
        if let Ok(spec) = std::env::var("HP3_TRIGGERS") {
            for item in spec.split(',') {
                if let Some((tag, tick)) = item.rsplit_once('@')
                    && tick.trim().parse::<u32>() == Ok(frame)
                {
                    let n = vm.db.names.intern(tag.trim());
                    let pawn = hp3_world::world(&mut vm).player.and_then(|pc| hp3_world::get(&mut vm, pc, "Pawn").as_obj());
                    let actors = hp3_world::world(&mut vm).actors.clone();
                    for a in actors {
                        if hp3_world::get(&mut vm, a, "Tag").as_name() == n {
                            hp3_world::fire(&mut vm, a, "Trigger", &mut [Value::Object(pawn), Value::Object(pawn)]);
                        }
                    }
                }
            }
        }
        // HP3_WALK=<actor>:<x>,<y>,<z>><x>,<y>@<tick>: as in hp3-run, the actor is put there and pushed towards the point.
        if let Ok(spec) = std::env::var("HP3_WALK")
            && let Some((what, tick)) = spec.split_once('@')
            && tick.parse::<u32>().is_ok_and(|t| frame >= t)
            && let Some((name, route)) = what.split_once(':')
            && let Some((from, to)) = route.split_once('>')
        {
            let num = |s: &str| -> Vec<f32> { s.split(',').filter_map(|v| v.parse().ok()).collect() };
            let (from, to) = (num(from), num(to));
            let actors = hp3_world::world(&mut vm).actors.clone();
            for a in actors {
                if !hp3_script::natives::object_path(&vm, a).ends_with(&format!(".{name}")) {
                    continue;
                }
                if Some(frame) == tick.parse::<u32>().ok() && from.len() == 3 {
                    hp3_world::physics::far_move(&mut vm, a, Vec3::new(from[0], from[1], from[2]), false, false);
                }
                if to.len() == 2 {
                    let at = hp3_world::physics::vec(&hp3_world::get(&mut vm, a, "Location"));
                    let dir = (glam::Vec2::new(to[0], to[1]) - at.truncate()).normalize_or_zero();
                    let accel = Value::Struct(vec![Value::Float(dir.x * 389.0), Value::Float(dir.y * 389.0), Value::Float(0.0)].into());
                    hp3_world::set(&mut vm, a, "Acceleration", accel);
                }
            }
        }
        hp3_world::tick(&mut vm, 1.0 / 60.0);
    }
    // HP3_SHOW_HUD=1 fades every HUD item in (they rest hidden until the game shows them).
    if std::env::var_os("HP3_SHOW_HUD").is_some()
        && let Some(pc) = hp3_world::world(&mut vm).player
        && let Some(hud) = hp3_world::get(&mut vm, pc, "myHUD").as_obj()
        && let Value::Array(items) = hp3_world::get(&mut vm, hud, "HudItems")
    {
        for it in items.iter().filter_map(Value::as_obj) {
            let _ = vm.event(it, "DoFadeIn", &mut []);
            if std::env::var_os("HP3_HUD_COUNTS").is_some() {
                let class = vm.db.objects.get(it).class.map(|c| vm.db.names.get(vm.db.structs[c.0 as usize].name).to_string()).unwrap_or_default();
                let count = hp3_world::fire(&mut vm, it, "GetCount", &mut []);
                let (show, x, y) = (hp3_world::get(&mut vm, it, "bDisplayCount"), hp3_world::get(&mut vm, it, "nCountMiddleX"), hp3_world::get(&mut vm, it, "nCountMiddleY"));
                eprintln!("hud item {class}: count {count:?} display {show:?} at {x:?},{y:?}");
            }
        }
        for _ in 0..30 {
            hp3_world::tick(&mut vm, 1.0 / 60.0);
        }
    }
    // HP3_OPEN_MENU=<package.Page> opens a menu page (the pause menu is HGame.HPPageMainMenu) before rendering.
    // HP3_VENDOR_ITEM=<class>: the vendor's item is the level's first actor of that class (for HGame.HPPageVendor).
    if let Ok(class) = std::env::var("HP3_VENDOR_ITEM") {
        let actors = hp3_world::world(&mut vm).actors.clone();
        let of = |vm: &mut Vm<'_>, name: &str| {
            let c = vm.db.find(name);
            actors.iter().copied().find(|&a| c.is_some_and(|c| vm.db.objects.get(a).class.is_some_and(|k| vm.is_child_of(k, c))))
        };
        let (mgr, item) = (of(&mut vm, "VendorManager"), of(&mut vm, &class));
        eprintln!("vendor {mgr:?} item {item:?}");
        if let Some(m) = mgr {
            hp3_world::set(&mut vm, m, "item", Value::Object(item));
        }
    }
    if let Ok(page) = std::env::var("HP3_OPEN_MENU") {
        let opened = hp3_world::interactions::open_menu(&mut vm, &page);
        eprintln!("open menu {page}: {opened}");
        for _ in 0..10 {
            hp3_world::tick(&mut vm, 1.0 / 60.0);
        }
    }
    // HP3_CLICK=x,y[;x,y...] clicks the menus at those points (of the output size) before rendering.
    if let Ok(clicks) = std::env::var("HP3_CLICK") {
        for c in clicks.split(';') {
            let (cw, ch): (u32, u32) = std::env::var("HP3_SIZE")
                .ok()
                .and_then(|s| s.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))))
                .unwrap_or((1280, 720));
            let _ = hp3_world::canvas::render(&mut vm, cw, ch);
            let v: Vec<f32> = c.split(',').filter_map(|x| x.trim().parse().ok()).collect();
            if v.len() == 2 {
                hp3_world::gui::mouse_move(&mut vm, v[0], v[1]);
                hp3_world::gui::mouse_button(&mut vm, true);
                hp3_world::gui::mouse_button(&mut vm, false);
            }
            for _ in 0..30 {
                hp3_world::tick(&mut vm, 1.0 / 60.0);
                // A level switch the game asks for is followed; the new level then runs a while.
                if let Some(url) = hp3_world::take_travel(&mut vm) {
                    pkg = hp3_world::travel(&mut vm, &url)?;
                    eprintln!("travelled to {}", pkg.name);
                    for _ in 0..ticks {
                        hp3_world::tick(&mut vm, 1.0 / 60.0);
                    }
                }
            }
        }
    }
    let statics = hp3_engine::static_exports(&mut vm, &pkg);
    // HP3_UNLIT=1 draws everything at full brightness.
    let inputs = hp3_engine::map_inputs(&mut vm, &loader, &pkg, std::env::var_os("HP3_UNLIT").is_none());
    let scene = scene::build_map(&loader, &pkg, &|i| statics.contains(&i), &inputs);
    let lighting = inputs.lighting;
    let renderer = Renderer::new_headless()?;
    let dynamic = Dynamic::new(&renderer);
    let mut cache = hp3_engine::MeshCache::default();
    let instances = hp3_engine::actor_instances(&mut vm, &loader, &renderer, &dynamic, &mut cache, lighting.as_ref(), None, None, 1.0);
    eprintln!("{} static batches, {} live actors drawn", scene.batches.len(), instances.len());
    // HP3_SOAK=<n>: keeps ticking and drawing for n more frames (HP3_HOLD=<key> held), to find per-frame leaks.
    if let Some(n) = std::env::var("HP3_SOAK").ok().and_then(|v| v.parse::<u32>().ok()) {
        if let Ok(key) = std::env::var("HP3_HOLD") {
            hp3_world::world(&mut vm).input.key_down(&key);
        }
        let before = cache.uploads;
        let mut slow: Vec<(f32, f32, u32)> = Vec::new();
        let mut soak_hud = hp3_engine::HudCache::default();
        for i in 0..n {
            let t = std::time::Instant::now();
            hp3_world::tick(&mut vm, 1.0 / 60.0);
            let tick_ms = t.elapsed().as_secs_f32() * 1000.0;
            let t = std::time::Instant::now();
            let _ = hp3_world::player_view(&mut vm);
            let view_ms = t.elapsed().as_secs_f32() * 1000.0;
            let t = std::time::Instant::now();
            let _ = hp3_engine::actor_instances(&mut vm, &loader, &renderer, &dynamic, &mut cache, lighting.as_ref(), None, None, 1.0);
            let inst_ms = t.elapsed().as_secs_f32() * 1000.0;
            let t = std::time::Instant::now();
            let _ = hp3_engine::hud_quads(&mut vm, &loader, &mut soak_hud, 1280, 720);
            slow.push((tick_ms + view_ms + inst_ms, t.elapsed().as_secs_f32() * 1000.0, i));
        }
        slow.sort_by(|a, b| (b.0 + b.1).total_cmp(&(a.0 + a.1)));
        for (t, d, i) in slow.iter().take(5) {
            eprintln!("soak: slowest frame +{i}: world {t:.1} ms, hud {d:.1} ms");
        }
        eprintln!("soak: {} frames, {} mesh uploads (was {before})", n, cache.uploads - before);
    }
    let pc = hp3_world::world(&mut vm).player.ok_or("no player")?;
    // The pawn, or (in a cutscene, which takes the pawn from the player) the controller itself.
    let mut pawn = hp3_world::get(&mut vm, pc, "Pawn").as_obj().unwrap_or(pc);
    // HP3_VIEW_CLASS=<class>[:n] frames the n-th actor of that class instead of the player.
    if let Ok(spec) = std::env::var("HP3_VIEW_CLASS") {
        let (class, n) = spec.split_once(':').map(|(c, n)| (c.to_string(), n.parse().unwrap_or(0))).unwrap_or((spec.clone(), 0));
        let actors = hp3_world::world(&mut vm).actors.clone();
        let matching: Vec<_> = actors
            .into_iter()
            .filter(|&a| {
                vm.db.objects.get(a).class.is_some_and(|c| vm.db.names.get(vm.db.structs[c.0 as usize].name).eq_ignore_ascii_case(&class))
            })
            .collect();
        pawn = *matching.get(n).ok_or("no actor of that class")?;
        eprintln!("framing {spec} at {:?}", hp3_world::get(&mut vm, pawn, "Location"));
    }
    let p = hp3_world::physics::vec(&hp3_world::get(&mut vm, pawn, "Location"));
    let yaw = hp3_world::get(&mut vm, pawn, "Rotation").fields().get(1).map(Value::as_int).unwrap_or(0);
    let k = std::f32::consts::TAU / 65536.0;
    let back = Vec3::new((yaw as f32 * k).cos(), (yaw as f32 * k).sin(), 0.0);
    let mut camera = Camera { position: p - back * 160.0 + Vec3::Z * 50.0, rotation: [-1500, yaw, 0], fov_degrees: 90.0 };
    // The game's own camera, when it runs and no actor was asked for.
    if std::env::var_os("HP3_VIEW_CLASS").is_none() {
        if let Some((position, rotation, fov)) = hp3_world::player_view(&mut vm) {
            eprintln!("game camera at {position:?} rotation {rotation:?} fov {fov}");
            camera = Camera { position, rotation, fov_degrees: fov + std::env::var("HP3_FOV_OFFSET").ok().and_then(|v| v.parse().ok()).unwrap_or(0.0) };
        }
    }
    // HP3_VIEW_CAM=x,y,z,pitch,yaw places the camera explicitly.
    if let Ok(c) = std::env::var("HP3_VIEW_CAM") {
        let v: Vec<f32> = c.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        if v.len() == 5 {
            camera = Camera { position: Vec3::new(v[0], v[1], v[2]), rotation: [v[3] as i32, v[4] as i32, 0], fov_degrees: 90.0 };
        }
    }
    // HP3_SIZE=<w>x<h> renders at another size (the menus pick their fonts by width).
    let (w, h) = std::env::var("HP3_SIZE")
        .ok()
        .and_then(|s| s.split_once('x').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?))))
        .unwrap_or((1280, 720));
    if std::env::var_os("HP3_FOG_DEBUG").is_some() {
        hp3_engine::debug_zone(&mut vm, map, camera.position);
    }
    let fog = hp3_engine::still_fog(&mut vm, map, camera.position);
    eprintln!("fog at the camera: {fog:?}");
    renderer.set_fog(fog);
    let gpu_scene = renderer.upload_scene(&scene);
    // A benchmark takes the actors the way the game does, seen from the camera (which also centres the characters' shadow on
    // the pawn nearest it).
    let instances = if std::env::var_os("HP3_BENCH").is_some() {
        let view = hp3_engine::View { eye: camera.position, forward: camera.forward(), fov_degrees: camera.fov_degrees };
        hp3_engine::actor_instances(&mut vm, &loader, &renderer, &dynamic, &mut cache, lighting.as_ref(), Some(view), None, 1.0)
    } else {
        instances
    };
    let refs: Vec<_> = instances.iter().map(|(m, t, l)| (m.as_ref(), *t, l.clone())).collect();
    // The HUD over the scene (HP3_NO_HUD=1 leaves it out).
    let mut hud_cache = hp3_engine::HudCache::default();
    let quads = if std::env::var_os("HP3_NO_HUD").is_none() {
        hp3_engine::hud_quads(&mut vm, &loader, &mut hud_cache, w, h)
    } else {
        Vec::new()
    };
    let mut quads = quads;
    quads.extend(hp3_engine::screen_flash(&mut vm, w, h));
    eprintln!("{} HUD quads", quads.len());
    let overlay = hp3_render::overlay::Overlay::new(&renderer);
    let images = |k: &hp3_assets::loader::ObjKey| hud_cache.image(&loader, k);
    let particle_renderer = hp3_render::particles::ParticleRenderer::new(&renderer);
    let mut particle_cache = hp3_engine::ParticleCache::default();
    let particle_quads = hp3_engine::particle_quads(&mut vm, &loader, &mut particle_cache, &camera);
    eprintln!("{} particle quads ({} particles alive)", particle_quads.len(), hp3_world::particles::live(&mut vm));
    let particle_images = |k: &hp3_assets::loader::ObjKey| loader.image_with_alpha(&loader.set.get(&k.0).ok()?, k.1);
    let particle_draw = particle_renderer.prepare(&renderer, &particle_quads, &particle_images);
    // HP3_BENCH=<frames>: times the frame with the characters' shadow off and on (see `bench`) before the picture is saved.
    if let Some(n) = std::env::var("HP3_BENCH").ok().and_then(|v| v.parse::<u32>().ok()) {
        bench(&renderer, &dynamic, &gpu_scene, &refs, &camera, w, h, n);
    }
    let rgba = renderer.render_frames_to_rgba(w, h, |color, depth| {
        vec![
            dynamic.draw_full(
                &renderer,
                &gpu_scene,
                &refs,
                particle_draw.as_ref().map(|d| (&particle_renderer, d)),
                &camera,
                color,
                depth,
                w as f32 / h as f32,
            ),
            overlay.draw(&renderer, &quads, &images, color, w, h),
        ]
    });
    write_png(out, w, h, &rgba)
}

/// Times `n` frames of the scene and actors with the characters' shadow off and `n` with it on, drawn the way the game draws
/// a window's frame (`FrameTargets`: the anti-aliasing setting's samples, `HP3_AA`) into a `w` x `h` picture. Each frame is
/// waited for, so the time is the GPU's; off and on alternate in blocks of ten, so clock changes hit both alike. Prints the
/// median and the mean of each and what the shadow adds.
#[allow(clippy::too_many_arguments)]
fn bench(
    r: &Renderer,
    dynamic: &Dynamic,
    scene: &hp3_render::gpu::GpuScene,
    refs: &[(&hp3_render::dynamic::GpuMesh, glam::Mat4, hp3_render::dynamic::ActorLight)],
    camera: &Camera,
    w: u32,
    h: u32,
    n: u32,
) {
    use hp3_render::quality;
    let picture = r.device.create_texture(&hp3_render::wgpu::TextureDescriptor {
        label: Some("bench"),
        size: hp3_render::wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        mip_level_count: 1,
        sample_count: 1,
        dimension: hp3_render::wgpu::TextureDimension::D2,
        format: r.color_format,
        usage: hp3_render::wgpu::TextureUsages::RENDER_ATTACHMENT,
        view_formats: &[],
    });
    let color = picture.create_view(&Default::default());
    let targets = hp3_render::gpu::FrameTargets::new(r, w, h);
    let target = targets.target(&color);
    let was = quality::actor_shadows();
    let frame = |on: bool| {
        quality::set_actor_shadows(on);
        let t = std::time::Instant::now();
        let cmd = dynamic.draw_frame(r, scene, refs, None, camera, &target, w as f32 / h as f32);
        r.queue.submit([cmd]);
        let _ = r.device.poll(hp3_render::wgpu::PollType::Wait);
        t.elapsed().as_secs_f64() * 1000.0
    };
    for on in [false, true, false, true] {
        for _ in 0..5 {
            frame(on);
        }
    }
    let mut times: [Vec<f64>; 2] = Default::default();
    for _ in 0..n.div_ceil(10) {
        for on in [false, true] {
            for _ in 0..10 {
                times[on as usize].push(frame(on));
            }
        }
    }
    quality::set_actor_shadows(was);
    let stats = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        (v[v.len() / 2], v.iter().sum::<f64>() / v.len() as f64)
    };
    let (off_med, off_mean) = stats(&mut times[0]);
    let (on_med, on_mean) = stats(&mut times[1]);
    eprintln!("bench: {}, {w}x{h}, {} samples, {} meshes", r.adapter_info, targets.target(&color).samples(), refs.len());
    eprintln!("bench: shadow off {off_med:.2} ms median ({off_mean:.2} mean), on {on_med:.2} ms median ({on_mean:.2} mean): the shadow adds {:.2} ms", on_med - off_med);
}

/// `hp3-view tex <HP3 folder> <package> <object path> <out.png>`: a texture as the engine decodes it (to look at its colours).
fn tex(root: &Path, package: &str, path: &str, out: &Path) -> Result<(), Box<dyn std::error::Error>> {
    let set = PackageSet::open(root)?;
    let loader = Loader::new(&set);
    let pkg = set.get(package)?;
    let want = format!("{package}.{path}");
    for i in 0..pkg.exports.len() {
        if pkg.ref_path(hp3_package::ObjRef::from_export(i)).eq_ignore_ascii_case(&want) {
            let img = loader.image(&pkg, i).ok_or("not decodable")?;
            // Over a white backdrop and over black, side by side, so alpha and colour can both be read.
            let (w, h) = (img.width as usize, img.height as usize);
            let mut px = vec![255u8; w * 2 * h * 4];
            for y in 0..h {
                for x in 0..w {
                    let s = &img.rgba[(y * w + x) * 4..(y * w + x) * 4 + 4];
                    let a = s[3] as f32 / 255.0;
                    for (k, back) in [(0usize, 255.0f32), (1, 0.0)] {
                        let d = (y * w * 2 + k * w + x) * 4;
                        for c in 0..3 {
                            px[d + c] = (s[c] as f32 * a + back * (1.0 - a)) as u8;
                        }
                        px[d + 3] = 255;
                    }
                }
            }
            eprintln!("{want}: {}x{}, masked {}, translucent {}", img.width, img.height, img.masked, img.translucent);
            for (name, (x, y)) in [("centre", (w / 2, h / 2)), ("quarter", (w / 4, h / 2)), ("corner", (2, 2))] {
                let s = &img.rgba[(y * w + x) * 4..(y * w + x) * 4 + 4];
                eprintln!("  {name}: rgba {:?}", s);
            }
            return write_png(out, (w * 2) as u32, h as u32, &px);
        }
    }
    Err(format!("no object {want}").into())
}
