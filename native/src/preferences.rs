use crate::util::*;
use eframe::egui::{self, Color32, FontId, TextStyle, Vec2};
use serde::{Deserialize, Serialize};
use std::path::Path;

pub fn kind_label(kind:&str)->&str {match kind{"document"=>"Books","text"=>"txtfiles",_=>kind}}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuiSettings {
    pub design_version:u32,
    pub scale: f32,
    pub theme: String,
    pub interface: String,
    pub crt: bool,
    pub gelatin_crt: bool,
    pub pixel_sidebar_crt: bool,
    pub show_chat_ad: bool,
    pub text_size: f32,
    pub compact: bool,
    pub card_width: f32,
    pub thumbnail_height: f32,
    pub results_per_page: usize,
    pub show_scores: bool,
    pub show_spicy: bool,
    pub show_degenerate: bool,
    pub ignore_useless_pages: bool,
    pub show_names: bool,
    pub show_paths: bool,
}
impl Default for GuiSettings {
    fn default() -> Self {
        Self {
            design_version:0,
            scale: 1.,
            theme: "light".into(),
            interface: "pixel-sidebar".into(),
            crt: true,
            gelatin_crt: false,
            pixel_sidebar_crt: false,
            show_chat_ad: true,
            text_size: 16.,
            compact: false,
            card_width: 240.,
            thumbnail_height: 150.,
            results_per_page: 24,
            show_scores: true,show_spicy:false,show_degenerate:false,
            ignore_useless_pages: true,
            show_names: true,
            show_paths: false,
        }
    }
}
impl GuiSettings {
    pub fn content_level(&self) -> crate::folder_labels::ContentLevel {
        crate::folder_labels::ContentLevel::from_preferences(self.show_spicy, self.show_degenerate)
    }

    pub fn gelatin(&self) -> bool {
        self.interface == "cobalt-gelatin"
    }

    pub fn sidebar_layout(&self) -> bool {
        matches!(self.interface.as_str(), "cobalt-gelatin" | "pixel-sidebar")
    }

    pub fn crt_enabled(&self) -> bool {
        match self.interface.as_str() {
            "cobalt-gelatin" => self.gelatin_crt,
            "pixel-sidebar" => self.pixel_sidebar_crt,
            _ => self.crt,
        }
    }

    pub fn crt_setting(&mut self) -> &mut bool {
        match self.interface.as_str() {
            "cobalt-gelatin" => &mut self.gelatin_crt,
            "pixel-sidebar" => &mut self.pixel_sidebar_crt,
            _ => &mut self.crt,
        }
    }

    pub fn sanitize(&mut self) {
        fn bound(x: f32, default: f32, low: f32, high: f32) -> f32 {
            if x.is_finite() {
                x.clamp(low, high)
            } else {
                default
            }
        }
        self.scale = bound(self.scale, 1., 0.75, 2.);
        self.text_size = bound(self.text_size, 15., 12., 22.);
        self.card_width = bound(self.card_width, 240., 200., 400.);
        self.thumbnail_height = bound(self.thumbnail_height, 150., 100., 280.);
        match self.interface.as_str() {
            "pixel-sidebar" | "cobalt-gelatin" => {}
            "current" | "cobalt-pinboard" => self.interface = "cobalt-gelatin".into(),
            _ => self.interface = "pixel-sidebar".into(),
        }
        if !["dark", "light", "system"].contains(&self.theme.as_str()) {
            self.theme = "dark".into();
        }
        if ![12, 24, 48, 96].contains(&self.results_per_page) {
            self.results_per_page = 24;
        }
    }
    pub fn load(path: &Path) -> Self {
        let all: serde_json::Value = read_json(path).unwrap_or_default();
        let mut p: Self = serde_json::from_value(all["gui"].clone()).unwrap_or_default();
        if p.design_version<2{
            p.theme="light".into();if p.text_size==15.{p.text_size=16.;}p.design_version=2;
        }
        p.sanitize();
        p
    }
    pub fn save(&self, path: &Path) -> Res<()> {
        merge(path, "gui", serde_json::to_value(self).map_err(err)?)
    }
    pub fn apply(&self, ctx: &egui::Context) {
        ctx.set_zoom_factor(self.scale);
        let mut fonts = egui::FontDefinitions::default();
        let pixel = matches!(self.interface.as_str(), "pixel" | "pixel-sidebar");
        let gelatin = self.gelatin();
        if pixel {
            let mut chat_font = fonts.families[&egui::FontFamily::Proportional].clone();
            chat_font.insert(0, "refseek-pixel-mixed".into());
            fonts.families.insert(egui::FontFamily::Name("refseek-pixel-mixed".into()), chat_font);
            for (name, data) in [
                ("refseek-pixel", include_bytes!("../resources/ui/refseek-pixel.ttf").as_slice()),
                ("refseek-pixel-input", include_bytes!("../resources/ui/refseek-pixel-input.ttf").as_slice()),
                ("refseek-pixel-mixed", include_bytes!("../resources/ui/refseek-pixel-mixed.ttf").as_slice()),
            ] {
                let mut font = egui::FontData::from_static(data);
                if name == "refseek-pixel" {
                    // The all-caps face has extra leading below the glyphs. Center
                    // the ink in the existing line box without moving hit targets.
                    font = font.tweak(egui::FontTweak {
                        y_offset_factor: 0.30,
                        ..Default::default()
                    });
                }
                fonts.font_data.insert(name.into(), font.into());
            }
            for family in [egui::FontFamily::Proportional, egui::FontFamily::Monospace] {
                fonts.families.entry(family).or_default().insert(0, "refseek-pixel".into());
            }
            let mut family = fonts.families[&egui::FontFamily::Proportional].clone();
            family.insert(0, "refseek-pixel-input".into());
            fonts.families.insert(egui::FontFamily::Name("refseek-pixel-input".into()), family);
        }
        let mut heading_family = egui::FontFamily::Proportional;
        if gelatin && let Some(windows) = std::env::var_os("WINDIR") {
            let fonts_dir = std::path::PathBuf::from(windows).join("Fonts");
            // Use the installed Windows serif without distributing system fonts.
            if let Some(data) = ["georgiab.ttf", "timesbd.ttf"].into_iter()
                .find_map(|file| std::fs::read(fonts_dir.join(file)).ok())
            {
                fonts.font_data.insert("gelatin-serif".into(), egui::FontData::from_owned(data).into());
                let mut family = fonts.families[&egui::FontFamily::Proportional].clone();
                family.insert(0, "gelatin-serif".into());
                heading_family = egui::FontFamily::Name("gelatin-serif".into());
                fonts.families.insert(heading_family.clone(), family);
            }
        }
        ctx.set_fonts(fonts);
        ctx.data_mut(|d| {
            d.insert_temp(egui::Id::new("pixel-input-font"), pixel);
            d.insert_temp(egui::Id::new("cobalt-gelatin"), gelatin);
        });
        // Install both themes so following a Windows theme change stays coherent.
        for theme in [egui::Theme::Dark, egui::Theme::Light] {
            let dark = theme == egui::Theme::Dark;
            let mut style = egui::Style::default();
            style.wrap_mode = Some(egui::TextWrapMode::Wrap);
            style.visuals = if dark {
                egui::Visuals::dark()
            } else {
                egui::Visuals::light()
            };
            if dark {
                style.visuals.panel_fill = Color32::from_rgb(17, 22, 31);
                style.visuals.window_fill = Color32::from_rgb(23, 30, 41);
                style.visuals.extreme_bg_color = Color32::from_rgb(12, 17, 25);
                style.visuals.selection.bg_fill = Color32::from_rgb(38, 91, 143);
                style.visuals.widgets.active.bg_fill = Color32::from_rgb(45, 111, 165);
            }
            style.spacing.item_spacing = if self.compact {
                Vec2::new(7., 5.)
            } else {
                Vec2::new(10., 9.)
            };
            style.spacing.button_padding = if self.compact {
                Vec2::new(9., 5.)
            } else {
                Vec2::new(12., 8.)
            };
            style
                .text_styles
                .insert(TextStyle::Body, FontId::proportional(self.text_size));
            style
                .text_styles
                .insert(TextStyle::Button, FontId::proportional(self.text_size));
            style.text_styles.insert(
                TextStyle::Small,
                FontId::proportional((self.text_size - 3.).max(10.)),
            );
            style.text_styles.insert(
                TextStyle::Heading,
                FontId::proportional(self.text_size + 5.),
            );
            style
                .text_styles
                .insert(TextStyle::Monospace, FontId::monospace(self.text_size - 1.));
            if pixel {
                let ink=Color32::from_rgb(17,19,43);let mint=Color32::from_rgb(134,217,255);let cream=Color32::from_rgb(255,253,243);let teal=Color32::from_rgb(23,59,255);let slate=Color32::from_rgb(32,42,76);
                let text=if dark{cream}else{ink};let edge=if dark{mint}else{ink};
                style.spacing.button_padding=Vec2::new(self.text_size*0.6,self.text_size*0.35);style.spacing.item_spacing=Vec2::new(8.,8.);
                style.spacing.interact_size.y=self.text_size*1.45+12.;
                style.spacing.scroll=egui::style::ScrollStyle::solid();
                style.spacing.scroll.foreground_color=true;style.spacing.scroll.bar_width=16.;style.spacing.scroll.handle_min_length=28.;
                style.spacing.scroll.bar_inner_margin=4.;
                style.visuals.override_text_color=None;
                style.visuals.panel_fill=if dark{Color32::from_rgb(9,11,23)}else{Color32::from_rgb(255,253,243)};
                style.visuals.window_fill=if dark{slate}else{cream};
                style.visuals.extreme_bg_color=if dark{ink}else{cream};
                style.visuals.faint_bg_color=if dark{slate}else{Color32::from_rgb(217,225,255)};
                style.visuals.hyperlink_color=if dark{mint}else{teal};
                style.visuals.selection.bg_fill=teal;style.visuals.selection.stroke=egui::Stroke::new(1.,cream);
                style.visuals.window_corner_radius=egui::CornerRadius::ZERO;
                style.visuals.window_stroke=egui::Stroke::new(1.,edge);
                for widget in [&mut style.visuals.widgets.noninteractive,&mut style.visuals.widgets.inactive,&mut style.visuals.widgets.hovered,&mut style.visuals.widgets.active,&mut style.visuals.widgets.open]{
                    widget.corner_radius=egui::CornerRadius::ZERO;widget.bg_stroke=egui::Stroke::new(1.,edge);widget.fg_stroke=egui::Stroke::new(1.,text);
                }
                style.visuals.widgets.inactive.bg_fill=if dark{slate}else{Color32::from_rgb(231,237,255)};
                style.visuals.widgets.inactive.weak_bg_fill=style.visuals.widgets.inactive.bg_fill;
                style.visuals.widgets.hovered.bg_fill=if dark{teal}else{mint};style.visuals.widgets.hovered.weak_bg_fill=style.visuals.widgets.hovered.bg_fill;
                style.visuals.widgets.active.bg_fill=if dark{teal}else{mint};style.visuals.widgets.active.fg_stroke=egui::Stroke::new(1.,text);
                style.visuals.widgets.active.weak_bg_fill=style.visuals.widgets.active.bg_fill;
                style.text_styles.insert(TextStyle::Heading,FontId::monospace(self.text_size*1.5));
                style.text_styles.insert(TextStyle::Button,FontId::monospace(self.text_size));
            }
            if self.interface == "cobalt-pinboard" || gelatin {
                let surface = if dark {Color32::from_rgb(33,35,48)} else {Color32::from_rgb(239,239,245)};
                let canvas = if dark {Color32::from_rgb(22,23,32)} else {crate::approved_ui::PAPER};
                let ink = if dark {Color32::WHITE} else {crate::approved_ui::INK};
                style.visuals.panel_fill = canvas;
                style.visuals.window_fill = canvas;
                style.visuals.extreme_bg_color = surface;
                style.visuals.faint_bg_color = surface;
                style.visuals.selection.bg_fill = crate::approved_ui::BLUE;
                style.visuals.selection.stroke = egui::Stroke::new(1.,Color32::WHITE);
                for widget in [&mut style.visuals.widgets.inactive, &mut style.visuals.widgets.hovered,
                    &mut style.visuals.widgets.active, &mut style.visuals.widgets.open] {
                    widget.corner_radius = egui::CornerRadius::same(8);
                    widget.bg_stroke = egui::Stroke::NONE;
                    widget.fg_stroke = egui::Stroke::new(1.,ink);
                }
                style.visuals.widgets.inactive.weak_bg_fill = surface;
                style.visuals.widgets.inactive.bg_fill = surface;
                style.visuals.hyperlink_color = if dark {crate::approved_ui::CYAN} else {crate::approved_ui::BLUE};
                if gelatin {
                    let (paper, face, accent) = if dark {
                        (crate::approved_ui::INK, Color32::from_rgb(25, 33, 58), crate::approved_ui::CYAN)
                    } else {
                        (crate::approved_ui::PAPER, Color32::from_rgb(239, 239, 244), crate::approved_ui::BLUE)
                    };
                    style.visuals.panel_fill = paper;
                    style.visuals.window_fill = paper;
                    style.visuals.extreme_bg_color = face;
                    style.visuals.faint_bg_color = face;
                    style.visuals.widgets.inactive.bg_fill = face;
                    style.visuals.widgets.inactive.weak_bg_fill = face;
                    style.visuals.widgets.noninteractive.bg_stroke =
                        egui::Stroke::new(1., if dark { Color32::from_rgb(70, 72, 90) } else { Color32::from_rgb(211, 209, 201) });
                    style.visuals.selection.bg_fill = accent;
                    style.visuals.selection.stroke = egui::Stroke::new(1., paper);
                    for widget in [&mut style.visuals.widgets.inactive, &mut style.visuals.widgets.hovered,
                        &mut style.visuals.widgets.active, &mut style.visuals.widgets.open] {
                        widget.corner_radius = egui::CornerRadius::same(5);
                    }
                    style.text_styles.insert(TextStyle::Heading, FontId::new(self.text_size + 7., heading_family.clone()));
                }
            }
            ctx.set_style_of(theme, style);
        }
        ctx.set_theme(match self.theme.as_str() {
            "light" => egui::ThemePreference::Light,
            "system" => egui::ThemePreference::System,
            _ => egui::ThemePreference::Dark,
        });
        // Handle shortcuts ourselves so the saved value and slider always agree.
        ctx.options_mut(|o| o.zoom_with_keyboard = false);
    }
}
pub fn merge(path: &Path, key: &str, value: serde_json::Value) -> Res<()> {
    let mut all: serde_json::Value = if path.exists() {
        read_json(path)?
    } else {
        serde_json::json!({})
    };
    let object = all
        .as_object_mut()
        .ok_or("Invalid settings file: expected an object")?;
    object.insert(key.into(), value);
    save_json(path, &all)
}

// Indexing choices live beside the other preferences and survive GUI saves.
pub const INDEX_KINDS:[&str;5]=["image","text","document","audio","video"];
pub fn index_kinds(path:&Path)->std::collections::HashSet<String> {
    let settings:serde_json::Value=read_json(path).unwrap_or_default();
    match settings["index_kinds"].as_array() {
        Some(values) if values.iter().all(|v|v.is_string()) => values.iter()
            .filter_map(|v|v.as_str()).filter(|v|INDEX_KINDS.contains(v)).map(str::to_string).collect(),
        _ => ["image".into()].into_iter().collect(),
    }
}
pub fn save_index_kinds(path:&Path,kinds:&std::collections::HashSet<String>)->Res<()> {
    let ordered=INDEX_KINDS.into_iter().filter(|k|kinds.contains(*k)).collect::<Vec<_>>();
    merge(path,"index_kinds",serde_json::json!(ordered))
}
pub fn preparation_workers(settings:&serde_json::Value)->usize {
    settings["prepare_workers"].as_u64().map(|n|n.min(crate::image_pipeline::maximum_workers() as u64) as usize)
        .unwrap_or_else(||crate::image_pipeline::worker_count(crate::image_pipeline::DEFAULT_WORKERS))
}
