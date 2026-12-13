//! Test only: draws an egui frame on the CPU into a PNG, so a page can be looked at
//! without a window or a GPU. Triangles are filled the way egui's own painter blends
//! them (premultiplied colours, in gamma space).

use std::collections::HashMap;

use egui::epaint::{ImageDelta, Primitive};
use egui::{Color32, Context, RawInput, Rect, TextureId, Ui, Vec2};

struct Tex {
    size: [usize; 2],
    pixels: Vec<Color32>,
}

impl Tex {
    fn at(&self, x: i64, y: i64) -> [f32; 4] {
        let x = x.clamp(0, self.size[0] as i64 - 1) as usize;
        let y = y.clamp(0, self.size[1] as i64 - 1) as usize;
        let c = self.pixels[y * self.size[0] + x];
        [c.r() as f32, c.g() as f32, c.b() as f32, c.a() as f32]
    }

    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        let (fx, fy) = (u * self.size[0] as f32 - 0.5, v * self.size[1] as f32 - 0.5);
        let (x0, y0) = (fx.floor(), fy.floor());
        let (tx, ty) = (fx - x0, fy - y0);
        let (x0, y0) = (x0 as i64, y0 as i64);
        let mut out = [0.0; 4];
        for (dx, dy, wgt) in [(0, 0, (1.0 - tx) * (1.0 - ty)), (1, 0, tx * (1.0 - ty)), (0, 1, (1.0 - tx) * ty), (1, 1, tx * ty)] {
            let c = self.at(x0 + dx, y0 + dy);
            for i in 0..4 {
                out[i] += c[i] * wgt;
            }
        }
        out
    }
}

/// Runs `ui` for `frames` frames (images load in the background meanwhile), then writes
/// the last one to `path`.
pub fn snapshot(ctx: &Context, size: Vec2, frames: usize, bg: Color32, path: &std::path::Path, mut ui: impl FnMut(&mut Ui)) {
    // The context only sends a texture when it changes, so they outlive one picture.
    thread_local!(static TEXTURES: std::cell::RefCell<HashMap<TextureId, Tex>> = Default::default());
    let mut textures = TEXTURES.take();
    let mut last = None;
    // The clock goes on from one picture to the next, as it does in a running app.
    static CLOCK: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    for _ in 0..frames {
        let input = RawInput { screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, size)), time: Some(f64::from(CLOCK.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) * 0.1), ..Default::default() };
        let mut out = ctx.run_ui(input, &mut ui);
        for (id, ImageDelta { image, pos, .. }) in out.textures_delta.set.iter().flat_map(|(id, ds)| ds.iter().map(move |d| (id, d))) {
            let egui::ImageData::Color(img) = image;
            match pos {
                None => {
                    textures.insert(*id, Tex { size: img.size, pixels: img.pixels.clone() });
                }
                Some([px, py]) => {
                    let Some(t) = textures.get_mut(id) else { continue };
                    for y in 0..img.size[1] {
                        for x in 0..img.size[0] {
                            t.pixels[(py + y) * t.size[0] + px + x] = img.pixels[y * img.size[0] + x];
                        }
                    }
                }
            }
        }
        for id in &out.textures_delta.free {
            textures.remove(id);
        }
        out.textures_delta.clear();
        // A pass egui threw away (it wants another to settle a size) draws nothing.
        if !out.shapes.is_empty() {
            last = Some(out);
        }
        std::thread::sleep(std::time::Duration::from_millis(40));
    }
    let out = last.expect("at least one frame");
    let ppp = out.pixels_per_point;
    let (w, h) = ((size.x * ppp) as usize, (size.y * ppp) as usize);
    let mut buf = vec![[bg.r() as f32, bg.g() as f32, bg.b() as f32, 255.0]; w * h];
    for prim in ctx.tessellate(out.shapes, ppp) {
        let Primitive::Mesh(mesh) = prim.primitive else { continue };
        let Some(tex) = textures.get(&mesh.texture_id) else { continue };
        let clip = prim.clip_rect;
        for tri in mesh.indices.as_chunks::<3>().0 {
            let v = tri.map(|i| &mesh.vertices[i as usize]);
            let p = v.map(|v| (v.pos.x * ppp, v.pos.y * ppp));
            let area = (p[1].0 - p[0].0) * (p[2].1 - p[0].1) - (p[2].0 - p[0].0) * (p[1].1 - p[0].1);
            if area.abs() < 1e-6 {
                continue;
            }
            let x0 = p.iter().map(|q| q.0).fold(f32::MAX, f32::min).max(clip.min.x * ppp).max(0.0).floor() as usize;
            let x1 = p.iter().map(|q| q.0).fold(f32::MIN, f32::max).min(clip.max.x * ppp).min(w as f32).ceil() as usize;
            let y0 = p.iter().map(|q| q.1).fold(f32::MAX, f32::min).max(clip.min.y * ppp).max(0.0).floor() as usize;
            let y1 = p.iter().map(|q| q.1).fold(f32::MIN, f32::max).min(clip.max.y * ppp).min(h as f32).ceil() as usize;
            for y in y0..y1 {
                for x in x0..x1 {
                    let (cx, cy) = (x as f32 + 0.5, y as f32 + 0.5);
                    let e = |a: (f32, f32), b: (f32, f32)| ((b.0 - a.0) * (cy - a.1) - (b.1 - a.1) * (cx - a.0)) / area;
                    let (l0, l1, l2) = (e(p[1], p[2]), e(p[2], p[0]), e(p[0], p[1]));
                    if l0 < -1e-4 || l1 < -1e-4 || l2 < -1e-4 {
                        continue;
                    }
                    let u = l0 * v[0].uv.x + l1 * v[1].uv.x + l2 * v[2].uv.x;
                    let vv = l0 * v[0].uv.y + l1 * v[1].uv.y + l2 * v[2].uv.y;
                    let t = tex.sample(u, vv);
                    let col = |f: fn(&Color32) -> u8| l0 * f(&v[0].color) as f32 + l1 * f(&v[1].color) as f32 + l2 * f(&v[2].color) as f32;
                    let vc = [col(Color32::r), col(Color32::g), col(Color32::b), col(Color32::a)];
                    let src: [f32; 4] = std::array::from_fn(|i| t[i] * vc[i] / 255.0);
                    let d = &mut buf[y * w + x];
                    let k = 1.0 - src[3] / 255.0;
                    for i in 0..4 {
                        d[i] = (src[i] + d[i] * k).min(255.0);
                    }
                }
            }
        }
    }
    let bytes: Vec<u8> = buf.iter().flat_map(|c| [c[0] as u8, c[1] as u8, c[2] as u8, 255]).collect();
    TEXTURES.set(textures);
    image::save_buffer(path, &bytes, w as u32, h as u32, image::ColorType::Rgba8).expect("write the preview");
}
