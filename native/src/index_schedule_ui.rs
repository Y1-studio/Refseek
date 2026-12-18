use super::{Command, egui};
use crate::{
    approved_ui as skin,
    index_schedule::{self, Schedule, Schedules, TimerMode},
    util::{display_path, key},
};
use std::{num::NonZeroU16, path::Path};

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Every,
    Daily,
    Off,
}

const MODES: [Mode; 3] = [Mode::Every, Mode::Daily, Mode::Off];
const MODE_LABELS: [&str; 3] = ["Every", "Daily at", "Off"];

struct Draft {
    mode: Mode,
    hours: String,
    hour: u8,
}

impl Draft {
    fn saved(schedule: Schedule) -> Self {
        Self {
            mode: match schedule.mode() {
                TimerMode::Off => Mode::Off,
                TimerMode::Interval(_) => Mode::Every,
                TimerMode::Daily(_) => Mode::Daily,
            },
            hours: schedule.hours.to_string(),
            hour: schedule.daily_hour.filter(|hour| *hour < 24).unwrap_or(0),
        }
    }

    fn requested_mode(&self) -> Option<TimerMode> {
        match self.mode {
            Mode::Every => self
                .hours
                .trim()
                .parse::<NonZeroU16>()
                .ok()
                .map(TimerMode::Interval),
            Mode::Daily => Some(TimerMode::Daily(self.hour)),
            Mode::Off => Some(TimerMode::Off),
        }
    }

    fn capture(&mut self, scene: u8) {
        self.mode = match scene {
            1 | 7 | 9 => Mode::Every,
            3 => Mode::Off,
            _ => Mode::Daily,
        };
        self.hours = match scene {
            7 => "0",
            9 => "65535",
            _ => "24",
        }
        .into();
        self.hour = if scene == 6 { 23 } else { 0 };
    }
}

struct Editor {
    id: egui::Id,
    frame: u64,
    draft: Draft,
    open_menu: Option<egui::Id>,
}

enum Action {
    Continue,
    Cancel,
    Save(TimerMode),
}

#[derive(Default)]
pub(super) struct State {
    pub schedules: Schedules,
    clock: Option<egui::TextureHandle>,
    editor: Option<Editor>,
}

impl State {
    pub fn is_open(&self) -> bool {
        self.editor.is_some()
    }

    pub fn dismiss(&mut self, ctx: &egui::Context) {
        if let Some(menu) = self.editor.take().and_then(|editor| editor.open_menu) {
            egui::Popup::close_id(ctx, menu);
        }
    }

    pub fn folder_header(
        &mut self,
        ui: &mut egui::Ui,
        path: &Path,
        ready: bool,
        capture: Option<bool>,
    ) -> Option<Command> {
        let folder_key = key(path);
        let schedule = self.schedules.get(&folder_key).copied().unwrap_or_default();
        let font = skin::size(ui);
        let clock_width = font + 11.;
        let line_height = ui.text_style_height(&egui::TextStyle::Body);
        let clock_room = ui.clip_rect().height() - ui.spacing().item_spacing.y;
        let clock_height = line_height.min(clock_room.max(22.));
        let header = ui.allocate_ui_with_layout(
            egui::vec2(ui.available_width(), line_height),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let width =
                    (ui.available_width() - clock_width - ui.spacing().item_spacing.x).max(0.);
                let name = display_path(path);
                ui.allocate_ui_with_layout(
                    egui::vec2(width, line_height),
                    egui::Layout::left_to_right(egui::Align::Center),
                    |ui| {
                        ui.set_width(width);
                        ui.add(egui::Label::new(egui::RichText::new(&name).strong()).truncate())
                            .on_hover_text(&name);
                    },
                );
                ui.push_id(&folder_key, |ui| {
                    self.timer(
                        ui,
                        path,
                        schedule,
                        ready,
                        egui::vec2(clock_width, clock_height),
                        capture,
                    )
                })
                .inner
            },
        );
        if capture.is_some() {
            ui.ctx().data_mut(|data| {
                data.insert_temp(egui::Id::new("index-schedule-header"), header.response.rect)
            });
        }
        header.inner
    }

    fn timer(
        &mut self,
        ui: &mut egui::Ui,
        path: &Path,
        schedule: Schedule,
        ready: bool,
        size: egui::Vec2,
        capture: Option<bool>,
    ) -> Option<Command> {
        let ctx = ui.ctx().clone();
        let frame_number = ctx.cumulative_frame_nr();
        if self
            .editor
            .as_ref()
            .is_some_and(|editor| frame_number.saturating_sub(editor.frame) > 1)
        {
            self.dismiss(&ctx);
        }
        let capture_scene = capture.and_then(|_| {
            ctx.data(|data| data.get_temp::<u8>(egui::Id::new("index-schedule-audit-state")))
        });
        let active = schedule.next.is_some() || capture_scene == Some(8);
        let name = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| display_path(path));
        let label = match schedule.next {
            Some(target) => format!(
                "Folder indexing timer for {name}. Next update {}",
                index_schedule::local_time(target, index_schedule::now())
            ),
            None => format!("Folder indexing timer for {name}. Automatic indexing off"),
        };
        let response = ui.add_enabled(
            ready,
            // The clock is painted below. Even an empty text atom has a line height.
            egui::Button::new(())
                .small()
                .min_size(size)
                .selected(active),
        );
        let response = response.on_hover_text(&label);
        response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, ready, &label));
        if capture.is_some() && !ui.clip_rect().contains_rect(response.rect) {
            response.scroll_to_me(Some(egui::Align::Center));
        }
        let popup_id = egui::Popup::default_response_id(&response);
        let was_open = self
            .editor
            .as_ref()
            .is_some_and(|editor| editor.id == popup_id);
        if !response.enabled() || !ui.is_rect_visible(response.rect) {
            if was_open {
                self.dismiss(&ctx);
            }
            return None;
        }
        let opening = (response.clicked() || capture == Some(true)) && !was_open;
        if opening {
            self.dismiss(&ctx);
            self.editor = Some(Editor {
                id: popup_id,
                frame: frame_number,
                draft: Draft::saved(schedule),
                open_menu: None,
            });
        } else if was_open && (response.clicked() || capture == Some(false)) {
            self.dismiss(&ctx);
        }
        let is_open = self
            .editor
            .as_ref()
            .is_some_and(|editor| editor.id == popup_id);
        if is_open {
            let tone = ui.visuals().selection.bg_fill;
            ui.painter().rect_filled(response.rect.shrink(1.), 0., tone);
        }
        let icon = self.clock.get_or_insert_with(|| clock_texture(&ctx));
        let length = skin::size(ui).min(size.y - 4.).max(0.);
        let icon_rect =
            egui::Rect::from_center_size(response.rect.center(), egui::Vec2::splat(length));
        ui.painter().image(
            icon.id(),
            icon_rect,
            egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
            egui::Color32::WHITE,
        );
        if active {
            let dot = egui::Rect::from_min_size(
                response.rect.right_bottom() - egui::Vec2::splat(7.),
                egui::Vec2::splat(4.),
            );
            ui.painter().rect_filled(
                dot,
                0.,
                if ui.visuals().dark_mode {
                    skin::CYAN
                } else {
                    skin::BLUE
                },
            );
        }
        if capture.is_some() {
            ctx.data_mut(|data| {
                data.insert_temp(egui::Id::new("index-schedule-clock"), response.rect);
                data.insert_temp(egui::Id::new("index-schedule-clock-clip"), ui.clip_rect());
                data.insert_temp(egui::Id::new("index-schedule-active"), active);
            });
        }
        if !is_open {
            return None;
        }
        let back = ctx.input_mut(|input| {
            input.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                || input.consume_key(egui::Modifiers::NONE, egui::Key::BrowserBack)
                || input.consume_key(egui::Modifiers::ALT, egui::Key::ArrowLeft)
        });
        if back {
            self.dismiss(&ctx);
            response.request_focus();
            return None;
        }
        let click = (!opening)
            .then(|| {
                ctx.input(|input| {
                    input
                        .pointer
                        .any_click()
                        .then(|| input.pointer.interact_pos())
                        .flatten()
                })
            })
            .flatten();
        if let Some(position) = click
            && let Some(previous) = ctx.read_response(popup_id)
            && !previous.rect.contains(position)
            && !self
                .editor
                .as_ref()
                .and_then(|editor| editor.open_menu)
                .and_then(|menu| ctx.read_response(menu))
                .is_some_and(|menu| menu.rect.contains(position))
        {
            self.dismiss(&ctx);
            return None;
        }
        let editor = self.editor.as_mut().unwrap();
        editor.frame = frame_number;
        if capture == Some(true) {
            editor.draft.capture(capture_scene.unwrap_or(2));
        }
        let viewport = ctx.content_rect();
        let right = response.rect.right() - viewport.left();
        let panel_width = (skin::size(ui) * 17.5)
            .min(right - 26.)
            .min(viewport.width() - 26.)
            .max(1.);
        let wide = viewport.width() >= 1050.
            || (response.rect.top() - viewport.top() < skin::size(ui) * 8.
                && response.rect.left() - viewport.left() >= panel_width + 36.);
        let pixel =
            ctx.data(|data| data.get_temp::<bool>(egui::Id::new("pixel-input-font"))) == Some(true);
        let mut frame = egui::Frame::popup(ui.style())
            .fill(skin::face(ui))
            .stroke(egui::Stroke::new(1., skin::ink(ui)))
            .inner_margin(egui::Margin::symmetric(12, 9));
        if pixel {
            frame = frame.corner_radius(0.).shadow(egui::Shadow {
                offset: [2, 2],
                blur: 0,
                spread: 0,
                color: skin::ink(ui),
            });
        }
        let previous_menu = editor.open_menu;
        let Some(output) = egui::Popup::from_response(&response)
            .align(if wide {
                egui::RectAlign::LEFT
            } else {
                egui::RectAlign::TOP_END
            })
            .align_alternatives(&[
                egui::RectAlign::TOP_END,
                egui::RectAlign::LEFT_END,
                egui::RectAlign::LEFT,
                egui::RectAlign::BOTTOM_END,
            ])
            // ComboBox menus occupy egui's single memory-backed popup slot. Keep
            // ownership of the editor until a click lies outside both layers.
            .close_behavior(egui::PopupCloseBehavior::IgnoreClicks)
            .width(panel_width)
            .frame(frame)
            .gap(6.)
            .show(|ui| {
                ui.set_width(panel_width);
                ui.spacing_mut().item_spacing.y = 3.;
                editor_contents(
                    ui,
                    editor,
                    schedule,
                    opening && capture.is_none(),
                    capture_scene,
                    capture.is_some(),
                    pixel,
                )
            })
        else {
            self.dismiss(&ctx);
            return None;
        };
        if capture.is_some() {
            audit_rect(&ctx, "index-schedule-popup", output.response.rect);
        }
        let (action, rendered_menu) = output.inner;
        let outside = click.is_some_and(|position| {
            !output.response.rect.contains(position)
                && !rendered_menu.is_some_and(|menu| menu.contains(position))
                && !previous_menu
                    .and_then(|menu| ctx.read_response(menu))
                    .is_some_and(|menu| menu.rect.contains(position))
        });
        if !matches!(action, Action::Continue) {
            self.dismiss(&ctx);
            response.request_focus();
        } else if outside {
            self.dismiss(&ctx);
        }
        match action {
            Action::Save(mode) => Some(Command::SetIndexSchedule {
                path: path.to_path_buf(),
                mode,
            }),
            _ => None,
        }
    }
}

fn audit_rect(ctx: &egui::Context, key: &str, rect: egui::Rect) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new(key), rect));
}

fn text_width(ui: &egui::Ui, text: &str, font: &egui::FontId) -> f32 {
    ui.painter()
        .layout_no_wrap(text.into(), font.clone(), ui.visuals().text_color())
        .size()
        .x
}

fn picker_chrome(ui: &egui::Ui) -> f32 {
    let spacing = ui.spacing();
    spacing.icon_width + spacing.icon_spacing + spacing.button_padding.x * 2.
}

fn picker_width(ui: &egui::Ui, options: &[impl AsRef<str>], font: &egui::FontId) -> f32 {
    let width = options
        .iter()
        .map(|text| text_width(ui, text.as_ref(), font))
        .fold(0., f32::max);
    (width + picker_chrome(ui)).ceil() + 2.
}

fn editor_contents(
    ui: &mut egui::Ui,
    editor: &mut Editor,
    schedule: Schedule,
    focus_mode: bool,
    capture_scene: Option<u8>,
    capture: bool,
    pixel: bool,
) -> (Action, Option<egui::Rect>) {
    let draft = &mut editor.draft;
    let mut font = egui::TextStyle::Body.resolve(ui.style());
    if pixel {
        font.family = egui::FontFamily::Name("refseek-pixel-mixed".into());
    }
    let mut rendered_menu = None;
    let mut open_menu = None;
    ui.horizontal_wrapped(|ui| {
        let spacing = ui.spacing_mut();
        spacing.button_padding.x = spacing.button_padding.x.min(5.);
        spacing.icon_spacing = spacing.icon_spacing.min(4.);
        spacing.icon_width = spacing.icon_width.min(14.);
        let selected = MODES
            .iter()
            .position(|mode| *mode == draft.mode)
            .unwrap_or(2);
        let mode = picker(
            ui,
            "index-schedule-mode",
            "Indexing schedule",
            &MODE_LABELS,
            selected,
            capture_scene == Some(4),
            capture,
            &font,
        );
        if focus_mode {
            mode.response.request_focus();
        }
        if let Some(index) = mode.choice {
            draft.mode = MODES[index];
        }
        rendered_menu = mode.rendered;
        open_menu = mode.open_id;
        match draft.mode {
            Mode::Daily => {
                let labels: [String; 24] =
                    std::array::from_fn(|hour| index_schedule::hour_label(hour as u8));
                if picker_width(ui, &labels, &font) > ui.available_size_before_wrap().x {
                    ui.end_row();
                }
                let hour = picker(
                    ui,
                    "index-schedule-hour",
                    "Hour of day",
                    &labels,
                    draft.hour as usize,
                    matches!(capture_scene, Some(5 | 6)),
                    capture,
                    &font,
                );
                if let Some(index) = hour.choice {
                    draft.hour = index as u8;
                }
                rendered_menu = hour.rendered.or(rendered_menu);
                open_menu = hour.open_id.or(open_menu);
            }
            Mode::Every => {
                let input_font = skin::input_font(ui);
                let max_digits = b'0'..=b'9';
                let digit_width = max_digits
                    .map(|digit| {
                        text_width(ui, &char::from(digit).to_string().repeat(5), &input_font)
                    })
                    .fold(0., f32::max);
                let width = digit_width.ceil() + 10.;
                let units_font = egui::TextStyle::Body.resolve(ui.style());
                if width + ui.spacing().item_spacing.x + text_width(ui, "hours", &units_font)
                    > ui.available_size_before_wrap().x
                {
                    ui.end_row();
                }
                let field = egui::TextEdit::singleline(&mut draft.hours)
                    .desired_width(width)
                    .char_limit(5)
                    .margin(egui::vec2(4., 1.))
                    .background_color(skin::paper(ui))
                    .font(input_font)
                    .show(ui);
                let units = ui.label("hours");
                if capture {
                    audit_rect(ui.ctx(), "index-schedule-interval", field.response.rect);
                    let text_rect = field.galley.rect.translate(field.galley_pos.to_vec2());
                    ui.ctx().data_mut(|data| {
                        data.insert_temp(
                            egui::Id::new("index-schedule-interval-text-fits"),
                            field.text_clip_rect.expand(1.).contains_rect(text_rect),
                        )
                    });
                }
                field.response.response.labelled_by(units.id);
            }
            Mode::Off => {}
        }
    });
    editor.open_menu = open_menu.filter(|id| egui::Popup::is_id_open(ui.ctx(), *id));
    let mode = draft.requested_mode();
    let now = index_schedule::now();
    let next = mode.map(|mode| index_schedule::preview(schedule, mode, now));
    let valid = matches!(next, Some(Ok(_)));
    if capture {
        ui.ctx()
            .data_mut(|data| data.insert_temp(egui::Id::new("index-schedule-validation"), !valid));
    }
    let ink = skin::ink(ui);
    let message = |text: String| egui::RichText::new(text).font(font.clone()).color(ink);
    match next {
        Some(Ok(Some(next))) => {
            let countdown =
                ui.add(egui::Label::new(message(index_schedule::countdown(next, now))).wrap());
            let date = ui.add(
                egui::Label::new(message(index_schedule::local_time(next, now)).strong()).wrap(),
            );
            if capture {
                audit_rect(ui.ctx(), "index-schedule-countdown", countdown.rect);
                audit_rect(ui.ctx(), "index-schedule-next", date.rect);
            }
        }
        Some(Ok(None)) => {
            ui.add(egui::Label::new(message("Manual updates only.".into())).wrap());
        }
        Some(Err(error)) => {
            ui.add(egui::Label::new(message(error)).wrap());
        }
        None => {
            ui.add(egui::Label::new(message("Enter 1 to 65535 hours.".into())).wrap());
        }
    }
    let action = ui
        .horizontal_wrapped(|ui| {
            let save = egui::Button::new(egui::RichText::new("Save").color(egui::Color32::WHITE))
                .small()
                .fill(skin::BLUE);
            let save = ui.add_enabled(valid, save);
            let cancel = ui.small_button("Cancel");
            if capture {
                audit_rect(ui.ctx(), "index-schedule-save", save.rect);
                audit_rect(ui.ctx(), "index-schedule-cancel", cancel.rect);
            }
            if save.clicked()
                && let Some(mode) = mode
            {
                Action::Save(mode)
            } else if cancel.clicked() {
                Action::Cancel
            } else {
                Action::Continue
            }
        })
        .inner;
    (action, rendered_menu)
}

struct Picker {
    response: egui::Response,
    choice: Option<usize>,
    rendered: Option<egui::Rect>,
    open_id: Option<egui::Id>,
}

fn picker(
    ui: &mut egui::Ui,
    salt: &str,
    label: &str,
    options: &[impl AsRef<str>],
    selected: usize,
    force_open: bool,
    capture: bool,
    font: &egui::FontId,
) -> Picker {
    let ctx = ui.ctx().clone();
    let button = ui.make_persistent_id(egui::Id::new(salt));
    let popup = button.with("popup");
    let highlight = popup.with("highlight");
    let was_open = egui::Popup::is_id_open(&ctx, popup);
    let previous_cursor = ctx
        .data(|data| data.get_temp::<usize>(highlight))
        .unwrap_or(selected);
    let mut cursor = if was_open && !force_open {
        previous_cursor
    } else {
        selected
    };
    let mut choice = None;
    let mut follow_cursor = !was_open || (force_open && previous_cursor != cursor);
    if was_open || ctx.memory(|memory| memory.has_focus(button)) {
        use egui::{Key, Modifiers};
        let (movement, accept, tab) = ctx.input_mut(|input| {
            let movement = [Key::ArrowUp, Key::ArrowDown, Key::Home, Key::End]
                .into_iter()
                .find(|key| input.consume_key(Modifiers::NONE, *key));
            let accept = was_open
                && (input.consume_key(Modifiers::NONE, Key::Enter)
                    || input.consume_key(Modifiers::NONE, Key::Space));
            (movement, accept, input.key_pressed(Key::Tab))
        });
        if let Some(movement) = movement {
            ctx.memory_mut(|memory| {
                memory.move_focus(egui::FocusDirection::None);
                if !memory.has_focus(button) {
                    memory.request_focus(button);
                }
            });
            cursor = match movement {
                Key::Home => 0,
                Key::End => options.len() - 1,
                Key::ArrowUp if was_open => cursor.saturating_sub(1),
                Key::ArrowDown if was_open => (cursor + 1).min(options.len() - 1),
                _ => cursor,
            };
            follow_cursor = true;
            if !was_open {
                egui::Popup::open_id(&ctx, popup);
            }
        }
        if accept {
            choice = Some(cursor);
            egui::Popup::close_id(&ctx, popup);
        } else if tab {
            egui::Popup::close_id(&ctx, popup);
        }
    }
    if force_open && !egui::Popup::is_id_open(&ctx, popup) {
        egui::Popup::open_id(&ctx, popup);
    }
    let width = picker_width(ui, options, font);
    let height = (ui.text_style_height(&egui::TextStyle::Body) * 7.)
        .min((ctx.content_rect().height() - 16.).max(1.));
    let parent_layer = ui.layer_id();
    let result = egui::ComboBox::from_id_salt(salt)
        .selected_text(egui::RichText::new(options[selected].as_ref()).font(font.clone()))
        .width(width)
        .height(height)
        .wrap_mode(egui::TextWrapMode::Extend)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show_ui(ui, |ui| {
            ctx.set_sublayer(parent_layer, ui.layer_id());
            if capture && salt == "index-schedule-hour" {
                ctx.data_mut(|data| {
                    data.insert_temp(
                        egui::Id::new("index-schedule-hour-presented"),
                        options.len(),
                    )
                });
            }
            for (index, option) in options.iter().enumerate() {
                let option = ui.selectable_label(
                    index == cursor,
                    egui::RichText::new(option.as_ref()).font(font.clone()),
                );
                if follow_cursor && index == cursor {
                    option.scroll_to_me(Some(egui::Align::Center));
                }
                if option.clicked() {
                    choice = Some(index);
                    ui.close();
                }
            }
        });
    result.response.widget_info(|| {
        let mut info =
            egui::WidgetInfo::labeled(egui::WidgetType::ComboBox, ui.is_enabled(), label);
        info.current_text_value = Some(options[selected].as_ref().into());
        info
    });
    if result.response.has_focus() {
        ctx.memory_mut(|memory| {
            memory.set_focus_lock_filter(
                button,
                egui::EventFilter {
                    vertical_arrows: true,
                    ..Default::default()
                },
            )
        });
    }
    if choice.is_some() {
        result.response.request_focus();
    }
    let open_id = egui::Popup::is_id_open(&ctx, popup).then_some(popup);
    if open_id.is_some() {
        ctx.data_mut(|data| data.insert_temp(highlight, cursor));
    }
    let rendered = result
        .inner
        .and_then(|_| ctx.read_response(popup))
        .map(|response| response.rect);
    if capture {
        audit_rect(&ctx, salt, result.response.rect);
        let label_width = text_width(ui, options[selected].as_ref(), font);
        ctx.data_mut(|data| {
            data.insert_temp(
                egui::Id::new(format!("{salt}-text-fits")),
                result.response.rect.width() >= label_width + picker_chrome(ui),
            )
        });
        if let Some(menu) = rendered {
            audit_rect(&ctx, "index-schedule-menu", menu);
        }
    }
    Picker {
        response: result.response,
        choice,
        rendered,
        open_id,
    }
}

fn clock_texture(ctx: &egui::Context) -> egui::TextureHandle {
    // Pixel-for-pixel raster of designs/indexing-schedule-2.3.0/pixel-clock.svg.
    let rows = [
        ".....OOOOOO.....",
        "...OOXXXXXXOO...",
        "...OXXXXXXXXO...",
        ".OOOXPPPPPPXOOO.",
        ".OXXPPPHHPPPXXO.",
        "OXXPPPPHHPPPPXXO",
        "OXXPPPPHHPPPPXXO",
        "OXXPPPPHHHHHPXXO",
        "OXXPPPPHHHHHPXXO",
        "OXXPPPPPPPPPPXXO",
        "OXXPPPPPPPPPPXXO",
        ".OXXPPPPPPPPXXO.",
        ".OOOXPPPPPPXOOO.",
        "...OXXXXXXXXO...",
        "...OOXXXXXXOO...",
        ".....OOOOOO.....",
    ];
    let pixels = rows
        .iter()
        .flat_map(|row| row.bytes())
        .map(|pixel| match pixel {
            b'O' => skin::INK,
            b'X' => skin::CYAN,
            b'P' => skin::PAPER,
            b'H' => skin::BLUE,
            _ => egui::Color32::TRANSPARENT,
        })
        .collect();
    ctx.load_texture(
        "indexing-timer-clock",
        egui::ColorImage::new([16, 16], pixels),
        egui::TextureOptions::NEAREST,
    )
}
