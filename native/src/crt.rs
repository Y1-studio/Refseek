//! CRT is painted between each native surface's interface and its content images.
//! Content stays in its original paint order; the effect excludes photo rectangles.
use eframe::egui::{self, Color32};
use std::{collections::VecDeque, sync::Arc};
#[derive(Clone)]
struct ContentImage {
    layer: egui::LayerId,
    clip: egui::Rect,
    rect: egui::Rect,
}
fn key(ctx: &egui::Context) -> egui::Id {
    egui::Id::new(("crt-content-paint", ctx.viewport_id()))
}
/// Opt-in scene transitions using the real painter and geometry cache.
pub fn manual_transition_check() -> crate::util::Res<serde_json::Value> {
    let ctx=egui::Context::default();
    let first=egui::Rect::from_min_size(egui::pos2(40.,40.),egui::vec2(80.,80.));
    let second=first.translate(egui::vec2(140.,0.));
    fn covers(output:&egui::FullOutput,point:egui::Pos2)->bool {
        output.shapes.iter().any(|entry| {
            if !entry.clip_rect.contains(point){return false;}
            let egui::Shape::Mesh(mesh)=&entry.shape else{return false;};
            if mesh.texture_id!=egui::TextureId::default(){return false;}
            mesh.indices.chunks_exact(3).any(|t|{
                let a=mesh.vertices[t[0] as usize].pos;let b=mesh.vertices[t[1] as usize].pos;let c=mesh.vertices[t[2] as usize].pos;
                let cross=|a:egui::Pos2,b:egui::Pos2,p:egui::Pos2|(b.x-a.x)*(p.y-a.y)-(b.y-a.y)*(p.x-a.x);
                if cross(a,b,c).abs()<0.00001{return false;}
                let sides=[cross(a,b,point),cross(b,c,point),cross(c,a,point)];
                sides.iter().all(|&n|n>=-0.001)||sides.iter().all(|&n|n<=0.001)
            })
        })
    }
    for repeat in 0..3 {
        for (scene,photo) in [("photo",Some(first)),("hidden",None),("moved",Some(second)),("closed",None)] {
            let output=ctx.run(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(500.,300.))),..Default::default()},|ctx|{
                begin_frame(ctx);
                egui::CentralPanel::default().show(ctx,|ui|{if let Some(rect)=photo{preserve_image(ui,rect,egui::TextureId::Managed(731));}});
                crt(ctx,true);
            });
            for (name,point) in [("old",egui::pos2(60.25,80.25)),("new",egui::pos2(200.25,80.25))] {
                let expected=photo.is_none_or(|rect|!rect.contains(point));
                if covers(&output,point)!=expected{return Err(format!("Native CRT {scene} kept an incorrect {name} photo cutout on repeat {repeat}"));}
            }
        }
    }
    let mut surface_checks=0;
    let mut surface_error=None;
    for _ in 0..3 {
        let _=ctx.run(egui::RawInput{screen_rect:Some(egui::Rect::from_min_size(egui::Pos2::ZERO,egui::vec2(500.,300.))),..Default::default()},|ctx|{
            begin_frame(ctx);
            egui::CentralPanel::default().show(ctx,|ui|{ui.label("Background");});
            let frame=egui::Frame::window(&ctx.style()).shadow(egui::epaint::Shadow{offset:[12,12],blur:24,spread:4,color:Color32::from_black_alpha(160)});
            if let Some(window)=egui::Window::new("Preview surface").id(egui::Id::new("crt-shadow-check")).order(egui::Order::Foreground).fixed_rect(egui::Rect::from_min_size(egui::pos2(80.,50.),egui::vec2(250.,160.))).collapsible(false).frame(frame).show(ctx,|ui|{ui.label("Foreground controls");}) {
                let layer=window.response.layer_id;
                let before=ctx.graphics(|g|g.get(layer).map_or(0,|list|list.all_entries().count()));
                crt(ctx,true);
                let clips=ctx.graphics(|g|g.get(layer).map(|list|list.all_entries().skip(before).map(|entry|entry.clip_rect).collect::<Vec<_>>()).unwrap_or_default());
                for clip in clips {
                    surface_checks+=1;
                    if !window.response.rect.expand(0.01).contains_rect(clip){surface_error=Some("Native CRT preview pass extends into its shadow".to_string());}
                }
            }
        });
    }
    if let Some(error)=surface_error{return Err(error);}
    if surface_checks==0{return Err("Native CRT shadow diagnostic did not paint a preview surface".into());}
    Ok(serde_json::json!({"passed":true,"photo_hidden_moved_closed":true,"cached_geometry_repeated":3,"stale_cutouts":false,"preview_filter_excludes_shadow":true,"preview_surface_checks":surface_checks}))
}
pub fn begin_frame(ctx: &egui::Context) {
    let id = key(ctx);
    ctx.data_mut(|d| d.get_temp_mut_or_default::<Vec<ContentImage>>(id).clear());
}
pub fn preserve_image(ui: &egui::Ui, rect: egui::Rect, texture: egui::TextureId) {
    preserve_rounded_image(ui, rect, texture, 0);
}
pub fn preserve_rounded_image(ui: &egui::Ui, rect: egui::Rect, texture: egui::TextureId, radius: u8) {
    let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
    if radius == 0 {
        ui.painter().image(texture, rect, uv, Color32::WHITE);
    } else {
        ui.painter().add(egui::epaint::RectShape::filled(rect, radius, Color32::WHITE).with_texture(texture, uv));
    }
    if rect.intersect(ui.clip_rect()).is_positive() {
        let id = key(ui.ctx());
        let image = ContentImage {
            layer: ui.layer_id(),
            clip: ui.clip_rect(),
            rect,
        };
        ui.ctx().data_mut(|d| {
            d.get_temp_mut_or_default::<Vec<ContentImage>>(id)
                .push(image);
        });
    }
}
pub fn crt(ctx: &egui::Context, enabled: bool) {
    if !enabled { return; }
    let id = key(ctx);
    let images = ctx.data(|d| d.get_temp::<Vec<ContentImage>>(id).unwrap_or_default());
    let mut layers = ctx.memory(|m| m.areas().visible_layer_ids());
    layers.insert(egui::LayerId::background());
    for image in &images {
        layers.insert(image.layer);
    }
    let screen = ctx.content_rect();
    for layer in layers {
        let bounds = ctx
            .graphics(|g| {
                g.get(layer).map(|list| {
                    list.all_entries().fold(egui::Rect::NOTHING, |rect, entry| {
                        rect.union(
                            entry
                                .shape
                                .visual_bounding_rect()
                                .intersect(entry.clip_rect),
                        )
                    })
                })
            })
            .unwrap_or(egui::Rect::NOTHING)
            .intersect(screen);
        // A window's paint bounds include its translucent shadow. Filtering
        // that halo paints the CRT over the already filtered window behind it.
        // Area bounds cover the actual surface and exclude the shadow.
        let bounds=egui::AreaState::load(ctx,layer.id).map_or(bounds,|area|bounds.intersect(area.rect()));
        if !bounds.is_positive() {
            continue;
        }
        let exclusions=images.iter().filter(|image|image.layer==layer).map(|image|image.rect.intersect(image.clip)).collect::<Vec<_>>();
        let painter=ctx.layer_painter(layer).with_clip_rect(bounds);
        for mesh in geometry(ctx,screen,bounds,&exclusions).iter(){painter.add(egui::Shape::mesh(mesh.clone()));}
    }
}

// Cache only the invariant CRT geometry. UI/content/image commands remain live.
// Include DPI and tessellation options so zoom and anti-alias changes rebuild it.
#[derive(Clone, PartialEq)]
struct GeometryKey {
    screen: egui::Rect,
    bounds: egui::Rect,
    pixels: f32,
    options: egui::epaint::TessellationOptions,
    exclusions: Vec<egui::Rect>,
}
#[derive(Clone)]
struct Geometry {
    key: GeometryKey,
    meshes: Arc<Vec<Arc<egui::epaint::Mesh>>>,
    vertices: usize,
}
#[derive(Clone, Default)]
struct GeometryCache(VecDeque<Geometry>);
fn geometry(
    ctx: &egui::Context,
    screen: egui::Rect,
    bounds: egui::Rect,
    exclusions: &[egui::Rect],
) -> Arc<Vec<Arc<egui::epaint::Mesh>>> {
    let key = GeometryKey {
        screen,
        bounds,
        pixels: ctx.pixels_per_point(),
        options: ctx.tessellation_options(|o| *o),
        exclusions: exclusions.to_vec(),
    };
    let id = egui::Id::new(("static-crt-geometry", ctx.viewport_id()));
    if let Some(meshes) = ctx.data_mut(|d| {
        let cache = d.get_temp_mut_or_default::<GeometryCache>(id);
        let index = cache.0.iter().position(|entry| entry.key == key)?;
        let entry = cache.0.remove(index).unwrap();
        let meshes = entry.meshes.clone();
        cache.0.push_back(entry);
        Some(meshes)
    }) {
        return meshes;
    }
    let mut shapes = Vec::new();
    let mut push = |rect:egui::Rect, radius, color| {
        let mut regions=vec![rect.intersect(bounds)];
        for cut in exclusions {
            regions=regions.into_iter().flat_map(|r|{
                let c=r.intersect(*cut);if !c.is_positive(){return vec![r];}
                [egui::Rect::from_min_max(r.min,egui::pos2(r.right(),c.top())),
                 egui::Rect::from_min_max(egui::pos2(r.left(),c.bottom()),r.max),
                 egui::Rect::from_min_max(egui::pos2(r.left(),c.top()),egui::pos2(c.left(),c.bottom())),
                 egui::Rect::from_min_max(egui::pos2(c.right(),c.top()),egui::pos2(r.right(),c.bottom()))]
                    .into_iter().filter(|r|r.is_positive()).collect()
            }).collect();
        }
        for rect in regions.into_iter().filter(|r|r.is_positive()) {
            shapes.push(egui::epaint::ClippedShape{clip_rect:bounds,shape:egui::Shape::rect_filled(rect,radius,color)});
        }
    };
    let mut y = screen.top() - 4.;
    while y < bounds.bottom() {
        if y + 1. > bounds.top() {
            push(
                egui::Rect::from_min_size(
                    egui::pos2(bounds.left(), y),
                    egui::vec2(bounds.width(), 1.),
                ),
                0.,
                Color32::from_black_alpha(64),
            );
        }
        y += 4.;
    }
    let mut x = screen.left();
    while x < bounds.right() {
        if x + 3. > bounds.left() {
            push(
                egui::Rect::from_min_size(
                    egui::pos2(x, bounds.top()),
                    egui::vec2(1., bounds.height()),
                ),
                0.,
                Color32::from_rgba_unmultiplied(255, 42, 42, 18),
            );
            push(
                egui::Rect::from_min_size(
                    egui::pos2(x + 2., bounds.top()),
                    egui::vec2(1., bounds.height()),
                ),
                0.,
                Color32::from_rgba_unmultiplied(35, 100, 255, 18),
            );
        }
        x += 3.;
    }
    for step in 0..18 {
        let r = bounds.shrink(step as f32 * 3.);
        if !r.is_positive() {
            break;
        }
        let alpha = ((18 - step) as f32 * 0.8) as u8;
        for edge in [
            egui::Rect::from_min_size(r.min, egui::vec2(r.width(), 3.)),
            egui::Rect::from_min_size(
                egui::pos2(r.left(), r.bottom() - 3.),
                egui::vec2(r.width(), 3.),
            ),
            egui::Rect::from_min_size(r.min, egui::vec2(3., r.height())),
            egui::Rect::from_min_size(
                egui::pos2(r.right() - 3., r.top()),
                egui::vec2(3., r.height()),
            ),
        ] {
            push(edge, 0., Color32::from_black_alpha(alpha));
        }
    }

    // Do not tessellate while holding the context's data lock.
    let meshes: Vec<_> = ctx
        .tessellate(shapes, key.pixels)
        .into_iter()
        .filter_map(|p| match p.primitive {
            egui::epaint::Primitive::Mesh(mesh) => Some(Arc::new(mesh)),
            _ => None,
        })
        .collect();
    let vertices = meshes.iter().map(|mesh| mesh.vertices.len()).sum::<usize>();
    let meshes = Arc::new(meshes);
    // Bounded LRU: at most eight surfaces and 200k cached vertices per viewport.
    if vertices <= 200_000 {
        ctx.data_mut(|d| {
            let cache = d.get_temp_mut_or_default::<GeometryCache>(id);
            while !cache.0.is_empty()
                && (cache.0.len() >= 8
                    || cache.0.iter().map(|entry| entry.vertices).sum::<usize>() + vertices
                        > 200_000)
            {
                cache.0.pop_front();
            }
            cache.0.push_back(Geometry {
                key,
                meshes: meshes.clone(),
                vertices,
            });
        });
    }
    meshes
}
