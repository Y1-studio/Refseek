//! Optional visual layer from the user's Refseek animation artwork.
use eframe::egui::{self,Color32,Vec2};
pub const MINT:Color32=Color32::from_rgb(134,217,255);
pub const TEAL:Color32=Color32::from_rgb(23,59,255);
pub fn wordmark(ui:&mut egui::Ui){
    let cell=(ui.available_width()/42.).floor().clamp(1.,4.);
    let color=if ui.visuals().dark_mode{MINT}else{TEAL};
    let(rect,response)=ui.allocate_exact_size(Vec2::new(42.*cell,7.*cell),egui::Sense::hover());
    response.on_hover_text("Refseek · Pixel Windows interface");
    for(y,row)in include_str!("../resources/ui/wordmark.txt").lines().enumerate(){for(x,pixel)in row.bytes().enumerate(){if pixel==b'#'{
        let position=rect.min+Vec2::new(x as f32*cell,y as f32*cell);
        ui.painter().rect_filled(egui::Rect::from_min_size(position,Vec2::splat(cell)),0.,color);
    }}}
}
pub use crate::crt::{begin_frame,preserve_image,crt};
pub fn grid(ui:&egui::Ui){
    let rect=ui.max_rect();let color=if ui.visuals().dark_mode{Color32::from_rgba_unmultiplied(158,244,231,13)}else{Color32::from_rgba_unmultiplied(6,14,21,14)};
    let mut x=rect.left();while x<rect.right(){ui.painter().vline(x,rect.y_range(),egui::Stroke::new(1.,color));x+=32.;}
    let mut y=rect.top();while y<rect.bottom(){ui.painter().hline(rect.x_range(),y,egui::Stroke::new(1.,color));y+=32.;}
}
pub fn titlebar(ui:&mut egui::Ui,title:&str){
    egui::Frame::new().fill(TEAL).inner_margin(egui::Margin::symmetric(9,5)).stroke(egui::Stroke::new(1.,MINT)).show(ui,|ui|{
        ui.set_min_width((ui.available_width()-2.).max(10.));ui.label(egui::RichText::new(title).monospace().color(Color32::from_rgb(255,246,229)));
    });ui.add_space(12.);
}
pub fn mascot(ui:&mut egui::Ui,texture:&mut Option<egui::TextureHandle>){
    if ui.available_height()<200.{return;}
    if texture.is_none(){if let Ok(image)=image::load_from_memory(include_bytes!("../resources/ui/mascot.png")){
        let rgba=image.to_rgba8();let color=egui::ColorImage::from_rgba_unmultiplied([rgba.width() as usize,rgba.height() as usize],&rgba);
        *texture=Some(ui.ctx().load_texture("refseek-pixel-mascot",color,egui::TextureOptions::NEAREST));
    }}
    if let Some(texture)=texture{let width=ui.available_width().min(100.);let size=Vec2::new(width,width*476./310.);
        ui.add_space(8.);ui.add(egui::Image::new((texture.id(),size)));ui.small("TEXT + IMAGE\nLESS DIGGING.");}
}
