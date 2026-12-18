//! Restricted, display-only Markdown. Source replies and generation are unchanged.
//! No HTML, links, resource loading, or executable markup is interpreted.
use eframe::egui::{
    self,
    text::{LayoutJob, TextFormat},
};
use std::{collections::VecDeque, ops::Range, sync::Arc};
const MAX_BYTES: usize = 65536;
const MAX_LINES: usize = 1024;
const MAX_RUNS: usize = 2048;
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq)]
pub struct Style {
    pub strong: bool,
    pub italic: bool,
    pub code: bool,
    pub heading: u8,
}
#[derive(Clone, Debug)]
pub struct Span {
    pub range: Range<usize>,
    pub style: Style,
}
#[derive(Clone, Default, Debug)]
pub struct Document {
    pub text: String,
    pub spans: Vec<Span>,
    pub fallback: bool,
}
impl Document {
    fn push(&mut self, text: &str, style: Style) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        if let Some(last) = self.spans.last_mut().filter(|s| s.style == style) {
            last.range.end = self.text.len();
        } else {
            self.spans.push(Span {
                range: start..self.text.len(),
                style,
            });
        }
    }
    fn plain(source: &str) -> Self {
        let mut doc = Self {
            fallback: true,
            ..Default::default()
        };
        doc.push(source, Style::default());
        doc
    }
    pub fn selected(&self, range: Range<usize>) -> String {
        self.text
            .chars()
            .skip(range.start)
            .take(range.end.saturating_sub(range.start))
            .collect()
    }
}
fn inline(source: &str, style: Style, depth: u8, doc: &mut Document) {
    if depth >= 4 {
        doc.push(source, style);
        return;
    }
    let mut i = 0;
    let mut literal = 0;
    while i < source.len() {
        let tail = &source[i..];
        let ch = tail.chars().next().unwrap();
        if ch == '\\' {
            if let Some(next) = tail[1..].chars().next().filter(|c| "\\*_`#".contains(*c)) {
                doc.push(&source[literal..i], style);
                doc.push(&next.to_string(), style);
                i += 1 + next.len_utf8();
                literal = i;
                continue;
            }
        }
        let token = if tail.starts_with('`') {
            Some("`")
        } else if tail.starts_with("**") {
            Some("**")
        } else if tail.starts_with("__") {
            Some("__")
        } else if ch == '*' {
            Some("*")
        } else if ch == '_'
            && !(i > 0
                && source[..i]
                    .chars()
                    .next_back()
                    .is_some_and(char::is_alphanumeric))
        {
            Some("_")
        } else {
            None
        };
        if let Some(token) = token {
            if let Some(end) = tail[token.len()..].find(token).filter(|n| *n > 0) {
                let end = i + token.len() + end;
                doc.push(&source[literal..i], style);
                let inner = &source[i + token.len()..end];
                let mut next = style;
                if token == "`" {
                    next.code = true;
                    doc.push(inner, next);
                } else {
                    if token.len() == 2 {
                        next.strong = true;
                    } else {
                        next.italic = true;
                    }
                    inline(inner, next, depth + 1, doc);
                }
                i = end + token.len();
                literal = i;
                if doc.spans.len() > MAX_RUNS {
                    return;
                }
                continue;
            }
        }
        i += ch.len_utf8();
    }
    doc.push(&source[literal..], style);
}
pub fn parse(source: &str) -> Document {
    if source.len() > MAX_BYTES || source.split('\n').count() > MAX_LINES {
        return Document::plain(source);
    }
    let mut doc = Document::default();
    let mut fenced = false;
    let mut first = true;
    for raw in source.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if line.starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if !first {
            doc.push("\n", Style::default());
        }
        first = false;
        if fenced {
            doc.push(
                line,
                Style {
                    code: true,
                    ..Default::default()
                },
            );
            continue;
        }
        let hashes = line.bytes().take_while(|c| *c == b'#').count();
        if (1..=3).contains(&hashes) && line.as_bytes().get(hashes) == Some(&b' ') {
            inline(
                line[hashes + 1..].trim_start(),
                Style {
                    strong: true,
                    heading: hashes as u8,
                    ..Default::default()
                },
                0,
                &mut doc,
            );
        } else if let Some(text) = line.strip_prefix("> ") {
            doc.push("│ ", Style::default());
            inline(
                text,
                Style {
                    italic: true,
                    ..Default::default()
                },
                0,
                &mut doc,
            );
        } else {
            let trimmed = line.trim_start_matches([' ', '\t']);
            let bullet = trimmed
                .as_bytes()
                .first()
                .is_some_and(|c| b"-*+".contains(c))
                && trimmed.as_bytes().get(1) == Some(&b' ');
            if bullet {
                doc.push("• ", Style::default());
                inline(trimmed[2..].trim_start(), Style::default(), 0, &mut doc);
            } else {
                inline(line, Style::default(), 0, &mut doc);
            }
        }
        if doc.spans.len() > MAX_RUNS {
            return Document::plain(source);
        }
    }
    if doc.text.is_empty() && !source.is_empty() {
        Document::plain(source)
    } else {
        doc
    }
}
#[derive(Default)]
pub struct Cache(VecDeque<(String, Arc<Document>)>);
impl Cache {
    pub fn get(&mut self, source: &str) -> Arc<Document> {
        if let Some(i) = self.0.iter().position(|(s, _)| s == source) {
            let entry = self.0.remove(i).unwrap();
            let doc = entry.1.clone();
            self.0.push_back(entry);
            return doc;
        }
        let doc = Arc::new(parse(source));
        if source.len() <= MAX_BYTES {
            while self.0.len() >= 64
                || self
                    .0
                    .iter()
                    .map(|(s, d)| s.len() + d.text.len())
                    .sum::<usize>()
                    + source.len()
                    + doc.text.len()
                    > 2 * 1024 * 1024
            {
                self.0.pop_front();
            }
            self.0.push_back((source.into(), doc.clone()));
        }
        doc
    }
}
fn layout(ui: &egui::Ui, doc: &Document, font: &egui::FontId, width: f32) -> Arc<egui::Galley> {
    let mut job = LayoutJob::default();
    job.wrap.max_width = (width - 1.).max(1.);
    for span in &doc.spans {
        let style = span.style;
        let font_size = if style.heading > 0 { font.size * 1.12 } else { font.size };
        let format = TextFormat {
            font_id: egui::FontId::new(
                font_size,
                if style.code {
                    egui::FontFamily::Monospace
                } else {
                    font.family.clone()
                },
            ),
            color: if style.strong {
                ui.visuals().strong_text_color()
            } else {
                ui.visuals().text_color()
            },
            background: if style.code {
                ui.visuals().faint_bg_color
            } else {
                egui::Color32::TRANSPARENT
            },
            italics: style.italic,
            line_height: Some(font_size * 1.5),
            ..Default::default()
        };
        job.append(&doc.text[span.range.clone()], 0., format);
    }
    let mut galley = ui.fonts_mut(|fonts| fonts.layout_job(job));
    // Egui's strong text changes color only. Synthesize weight for these reply
    // glyphs, without replacing the app font or changing selection coordinates.
    if !doc.spans.iter().any(|s| s.style.strong) {
        return galley;
    }
    let mut bold = Vec::new();
    for span in &doc.spans {
        bold.extend(std::iter::repeat_n(
            span.style.strong,
            doc.text[span.range.clone()].chars().count(),
        ));
    }
    if bold.iter().any(|b| *b) {
        let galley = Arc::make_mut(&mut galley);
        let mut at = 0;
        let mut vertices = 0;
        let mut indices = 0;
        for placed in &mut galley.rows {
            let row = Arc::make_mut(&mut placed.row);
            let mesh = &mut row.visuals.mesh;
            let original_len = mesh.vertices.len();
            let mut added = false;
            for glyph in &row.glyphs {
                let is_bold = bold.get(at).copied().unwrap_or(false);
                at += 1;
                if !is_bold || glyph.chr.is_whitespace() {
                    continue;
                }
                let base = glyph.first_vertex as usize;
                if base + 4 > original_len {
                    continue;
                }
                let mut quad = mesh.vertices[base..base + 4].to_vec();
                for v in &mut quad {
                    v.pos.x += 0.45;
                }
                let next = mesh.vertices.len() as u32;
                mesh.vertices.extend(quad);
                mesh.indices
                    .extend([next, next + 1, next + 2, next + 2, next + 1, next + 3]);
                vertices += 4;
                indices += 6;
                added = true;
            }
            if placed.ends_with_newline {
                at += 1;
            }
            if added {
                row.visuals.glyph_vertex_range.end = mesh.vertices.len();
                row.visuals.mesh_bounds.max.x += 0.45;
            }
        }
        galley.num_vertices += vertices;
        galley.num_indices += indices;
        galley.mesh_bounds.max.x += 0.45;
    }
    galley
}
pub fn show(
    ui: &mut egui::Ui,
    doc: &Document,
    font: &egui::FontId,
    id: egui::Id,
    selectable: bool,
) -> Option<String> {
    if !selectable {
        let galley = layout(ui, doc, font, ui.available_width());
        ui.add(egui::Label::new(galley).selectable(false));
        return None;
    }
    let mut visible = doc.text.as_str();
    let mut layouter =
        |ui: &egui::Ui, _: &dyn egui::TextBuffer, width: f32| layout(ui, doc, font, width);
    let output = egui::TextEdit::multiline(&mut visible)
        .id(id)
        .frame(egui::Frame::NONE)
        .desired_width(ui.available_width())
        .desired_rows(doc.text.lines().count().clamp(2, 24))
        .layouter(&mut layouter)
        .show(ui);
    output
        .cursor_range
        .filter(|r| !r.is_empty())
        .map(|r| doc.selected(r.as_sorted_char_range()))
        .filter(|s| !s.trim().is_empty())
}

/// Opt-in display checks; no catalog, network, model or saved chat is accessed.
pub fn manual(home: &std::path::Path) -> crate::util::Res<serde_json::Value> {
    let fixtures: Vec<serde_json::Value> = crate::util::read_json(&home.join("fixtures.json"))?;
    for fixture in &fixtures {
        let source = fixture["source"].as_str().ok_or("Missing fixture source")?;
        let doc = parse(source);
        if doc.text != fixture["text"].as_str().ok_or("Missing fixture text")?
            || doc.fallback != fixture["fallback"].as_bool().unwrap_or(false)
        {
            return Err(format!("Formatting mismatch: {}", fixture["name"]));
        }
    }
    let ctx = egui::Context::default();
    let doc = parse("**Appearance:** Cyan hair, raised arms.\n\n`full frame`");
    let id = egui::Id::new("format-selection-check");
    let start = doc.text.chars().position(|c| c == 'C').unwrap();
    let expected = "Cyan hair, raised arms";
    let mut selected = None;
    for frame in 0..3 {
        let _ = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(900., 600.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    if frame == 1 {
                        ctx.memory_mut(|memory| memory.request_focus(id));
                        let mut state = egui::TextEdit::load_state(ctx, id).unwrap();
                        state
                            .cursor
                            .set_char_range(Some(egui::text::CCursorRange::two(
                                egui::text::CCursor::new(start),
                                egui::text::CCursor::new(start + expected.chars().count()),
                            )));
                        state.store(ctx, id);
                    }
                    let font = egui::FontId::proportional(22.);
                    selected = show(ui, &doc, &font, id, true);
                    let _ = show(
                        ui,
                        &parse("**Streaming** partial *"),
                        &font,
                        id.with("stream"),
                        false,
                    );
                });
            },
        );
    }
    if selected.as_deref() != Some(expected) {
        return Err(format!("Visible selection mismatch: {selected:?}"));
    }
    Ok(
        serde_json::json!({"passed":true,"parser_cases":fixtures.len(),"native_formatted_selection":selected,"streaming_layout":true}),
    )
}
