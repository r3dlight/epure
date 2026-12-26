//! Interface: the display (what comes out, and above it what was taken off, in the colour of the
//! part that took it), then one card per part.

use crate::clean::{kind, Column};
use crate::i18n::{Lang, Strings};
use crate::scope::Scope;
use crate::EpureParams;
use nih_plug::prelude::{BoolParam, Editor, Enum, EnumParam, FloatParam, Param, ParamSetter};
use nih_plug_egui::create_egui_editor;
use nih_plug_egui::egui::{self, pos2, vec2, Align2, Color32, FontId, Mesh, Pos2, Rect, Sense, Shape, Stroke, Vec2};
use std::f32::consts::PI;
use std::sync::Arc;

pub const WIDTH: u32 = 1000;
pub const HEIGHT: u32 = 616;

const HEADER: f32 = 46.0;
const MARGIN: f32 = 16.0;
const SCOPE_BOTTOM: f32 = 372.0;
const CARDS_TOP: f32 = 384.0;
const CARDS_BOTTOM: f32 = 584.0;
const CARD_GAP: f32 = 8.0;
const HINTS: f32 = 26.0;

const FACE: Color32 = Color32::from_rgb(23, 25, 31);
const WELL: Color32 = Color32::from_rgb(14, 16, 21);
const CARD: Color32 = Color32::from_rgb(31, 34, 42);
const LINE: Color32 = Color32::from_rgb(44, 48, 58);
const TEXT: Color32 = Color32::from_rgb(226, 230, 238);
const TEXT_DIM: Color32 = Color32::from_rgb(134, 143, 158);
const BUTTON: Color32 = Color32::from_rgb(48, 53, 64);
const BUTTON_HOVER: Color32 = Color32::from_rgb(63, 69, 83);
const OUTPUT: Color32 = Color32::from_rgb(84, 198, 226);
const WARNING: Color32 = Color32::from_rgb(244, 208, 104);
const ACCENT_INK: Color32 = Color32::from_rgb(8, 30, 38);

/// The colour of each part, in the order of the cards: low cut, noise, clicks, pops, sibilants,
/// breaths, gaps.
const PARTS: [Color32; 7] = [
    Color32::from_rgb(150, 160, 178),
    Color32::from_rgb(72, 190, 168),
    Color32::from_rgb(240, 92, 120),
    Color32::from_rgb(255, 146, 92),
    Color32::from_rgb(244, 208, 104),
    Color32::from_rgb(138, 150, 255),
    Color32::from_rgb(112, 122, 140),
];
const NOISE: usize = 1;
const CLICKS: usize = 2;
const POPS: usize = 3;
const SIBILANTS: usize = 4;
const BREATHS: usize = 5;
const GAPS: usize = 6;

/// Bottom of the display, in dBFS.
const FLOOR_DB: f32 = -84.0;
/// Seconds a card keeps showing the deepest gain of its part.
const HOLD_SECONDS: f32 = 0.4;

struct State {
    params: Arc<EpureParams>,
    scope: Arc<Scope>,
    text: &'static Strings,
    /// What the display shows, oldest first; kept as it is while frozen.
    columns: Vec<Column>,
    frozen: bool,
}

fn stroke(width: f32, color: Color32) -> Stroke {
    Stroke::new(width, color)
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let channel = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t.clamp(0.0, 1.0)).round() as u8;
    Color32::from_rgb(channel(a.r(), b.r()), channel(a.g(), b.g()), channel(a.b(), b.b()))
}

fn polar(center: Pos2, radius: f32, angle: f32) -> Pos2 {
    center + radius * vec2(angle.cos(), angle.sin())
}

fn arc(center: Pos2, radius: f32, from: f32, to: f32) -> Vec<Pos2> {
    let steps = (((to - from).abs() * radius / 3.0).ceil() as usize).max(2);
    (0..=steps)
        .map(|step| polar(center, radius, from + (to - from) * step as f32 / steps as f32))
        .collect()
}

fn set<P: Param>(setter: &ParamSetter, param: &P, value: P::Plain) {
    setter.begin_set_parameter(param);
    setter.set_parameter(param, value);
    setter.end_set_parameter(param);
}

fn decibels(amplitude: f32) -> f32 {
    20.0 * amplitude.max(1e-7).log10()
}

pub fn create(params: Arc<EpureParams>, scope: Arc<Scope>) -> Option<Box<dyn Editor>> {
    create_egui_editor(
        params.editor_state.clone(),
        State {
            params,
            scope,
            text: Lang::system().strings(),
            columns: Vec::new(),
            frozen: false,
        },
        |ctx, _| {
            let mut visuals = egui::Visuals::dark();
            visuals.panel_fill = FACE;
            visuals.window_fill = CARD;
            visuals.window_stroke = stroke(1.0, LINE);
            visuals.override_text_color = Some(TEXT);
            ctx.set_visuals(visuals);
        },
        move |ctx, setter, state| {
            state.text = Lang::from_setting(&state.params.language.read()).strings();
            if !state.frozen || state.columns.is_empty() {
                let shown = (state.params.zoom.value().seconds() / state.scope.step_seconds()) as usize;
                state.scope.read(shown, &mut state.columns);
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::new().fill(FACE))
                .show(ctx, |ui| {
                    let full = ui.max_rect();
                    let (left, top) = (full.left(), full.top());
                    let header_rect = Rect::from_min_max(full.min, pos2(full.right(), top + HEADER));
                    let scope_rect = Rect::from_min_max(
                        pos2(left + MARGIN, top + HEADER + 10.0),
                        pos2(full.right() - MARGIN, top + SCOPE_BOTTOM),
                    );
                    header(ui, setter, state, header_rect);
                    draw_scope(ui, state, scope_rect);
                    cards(ui, setter, state, full);
                    ui.painter().text(
                        pos2(full.center().x, full.bottom() - HINTS / 2.0 - 3.0),
                        Align2::CENTER_CENTER,
                        state.text.hints,
                        FontId::proportional(11.0),
                        mix(TEXT_DIM, FACE, 0.25),
                    );
                });
            // The display scrolls: there is always something new to draw.
            ctx.request_repaint();
        },
    )
}

/// A wave with its rough top taken off: a clean line under what is left of the noise.
fn draw_logo(painter: &egui::Painter, center: Pos2, size: f32) {
    let at = |x: f32, y: f32| center + vec2(x, y) * size;
    let heights = [0.35, 0.8, 0.5, 1.0, 0.6, 0.3, 0.75];
    for (n, height) in heights.iter().enumerate() {
        let x = -1.2 + 0.4 * n as f32;
        painter.line_segment([at(x, 0.9), at(x, 0.9 - 1.8 * height)], stroke(size * 0.22, OUTPUT));
    }
    painter.line_segment([at(-1.45, -0.55), at(1.45, -0.55)], stroke(size * 0.2, PARTS[BREATHS]));
}

/// A button; lit in `lit` while `on` is true.
fn button(ui: &mut egui::Ui, rect: Rect, id: &str, label: &str, on: bool, lit: Color32) -> egui::Response {
    let response = ui.interact(rect, ui.id().with(id), Sense::click());
    let fill = match (on, response.hovered()) {
        (true, false) => lit,
        (true, true) => mix(lit, Color32::WHITE, 0.15),
        (false, true) => BUTTON_HOVER,
        (false, false) => BUTTON,
    };
    ui.painter().rect_filled(rect, 6.0, fill);
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(12.5),
        if on { ACCENT_INK } else { TEXT },
    );
    response
}

/// A row of buttons for a parameter with a few choices.
fn selector<E: Enum + PartialEq + 'static>(
    ui: &mut egui::Ui,
    setter: &ParamSetter,
    param: &EnumParam<E>,
    rect: Rect,
    labels: &[&str],
    tip: &str,
) {
    ui.painter().rect_filled(rect, 7.0, WELL);
    let current = param.value().to_index();
    let width = rect.width() / labels.len() as f32;
    for (index, label) in labels.iter().enumerate() {
        let cell =
            Rect::from_min_size(rect.min + vec2(index as f32 * width, 0.0), vec2(width, rect.height())).shrink(2.5);
        let response = ui
            .interact(cell, ui.id().with((labels[0], index)), Sense::click())
            .on_hover_text(tip);
        let on = index == current;
        if on {
            ui.painter().rect_filled(cell, 5.0, OUTPUT);
        } else if response.hovered() {
            ui.painter().rect_filled(cell, 5.0, BUTTON);
        }
        ui.painter().text(
            cell.center(),
            Align2::CENTER_CENTER,
            *label,
            FontId::proportional(12.5),
            if on { ACCENT_INK } else { TEXT },
        );
        if response.clicked() && !on {
            set(setter, param, E::from_index(index));
        }
    }
}

fn header(ui: &mut egui::Ui, setter: &ParamSetter, state: &mut State, rect: Rect) {
    let text = state.text;
    let painter = ui.painter().clone();
    let middle = rect.center().y + 2.0;
    draw_logo(&painter, pos2(rect.left() + 32.0, middle), 9.0);
    let name = painter.text(
        pos2(rect.left() + 54.0, middle),
        Align2::LEFT_CENTER,
        "Épure",
        FontId::proportional(19.0),
        TEXT,
    );
    painter.text(
        pos2(name.right() + 10.0, middle + 2.0),
        Align2::LEFT_CENTER,
        text.subtitle,
        FontId::proportional(12.0),
        TEXT_DIM,
    );

    let top = middle - 13.0;
    let width_of = |label: &str, font: f32| {
        painter
            .layout_no_wrap(label.to_owned(), FontId::proportional(font), TEXT)
            .size()
            .x
    };
    let mut right = rect.right() - MARGIN;
    let mut place = |width: f32| {
        let cell = Rect::from_min_size(pos2(right - width, top), vec2(width, 26.0));
        right -= width + 10.0;
        cell
    };
    let language = Lang::from_setting(&state.params.language.read());
    if button(
        ui,
        place(40.0),
        "language",
        &language.code().to_uppercase(),
        false,
        OUTPUT,
    )
    .on_hover_text(text.language_tip)
    .clicked()
    {
        *state.params.language.write() = language.next().code().to_owned();
    }
    if button(
        ui,
        place(width_of(text.freeze, 12.5) + 26.0),
        "freeze",
        text.freeze,
        state.frozen,
        OUTPUT,
    )
    .on_hover_text(text.freeze_tip)
    .clicked()
    {
        state.frozen = !state.frozen;
    }
    selector(
        ui,
        setter,
        &state.params.zoom,
        place(150.0),
        &["5 s", "10 s", "20 s"],
        text.zoom_tip,
    );
    let bypass = &state.params.bypass;
    if button(
        ui,
        place(width_of(text.bypass, 12.5) + 30.0),
        "bypass",
        text.bypass,
        bypass.value(),
        WARNING,
    )
    .on_hover_text(text.bypass_tip)
    .clicked()
    {
        set(setter, bypass, !bypass.value());
    }
    let centre = &state.params.centre;
    if button(
        ui,
        place(width_of(text.centre, 12.5) + 26.0),
        "centre",
        text.centre,
        centre.value(),
        OUTPUT,
    )
    .on_hover_text(text.centre_tip)
    .clicked()
    {
        set(setter, centre, !centre.value());
    }
    let delta = &state.params.delta;
    if button(
        ui,
        place(width_of(text.delta, 12.5) + 30.0),
        "delta",
        text.delta,
        delta.value(),
        WARNING,
    )
    .on_hover_text(text.delta_tip)
    .clicked()
    {
        set(setter, delta, !delta.value());
    }
}

/// Which part a column owes what it lost to, most telling first.
fn part_of(column: &Column) -> usize {
    if column.kinds & kind::CLICK != 0 {
        CLICKS
    } else if column.kinds & kind::POP != 0 && column.pop_db < -0.5 {
        POPS
    } else if column.kinds & kind::SIBILANT != 0 && column.sibilance_db < -0.5 {
        SIBILANTS
    } else if column.kinds & kind::BREATH != 0 {
        BREATHS
    } else if column.kinds & kind::GAP != 0 && column.gain_db < -0.5 {
        GAPS
    } else {
        NOISE
    }
}

fn draw_scope(ui: &mut egui::Ui, state: &mut State, rect: Rect) {
    let text = state.text;
    ui.interact(rect, ui.id().with("scope"), Sense::hover())
        .on_hover_text(text.scope_tip);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 8.0, WELL);

    // Four lanes of marks at the top, then the levels down to the floor.
    const LANES: [(usize, u8); 4] = [
        (BREATHS, kind::BREATH),
        (SIBILANTS, kind::SIBILANT),
        (POPS, kind::POP),
        (CLICKS, kind::CLICK),
    ];
    let lanes_bottom = rect.top() + 8.0 + 7.0 * LANES.len() as f32;
    let plot = Rect::from_min_max(
        pos2(rect.left() + 34.0, lanes_bottom + 8.0),
        pos2(rect.right() - 8.0, rect.bottom() - 8.0),
    );
    let height = |db: f32| plot.bottom() - ((db - FLOOR_DB) / -FLOOR_DB).clamp(0.0, 1.0) * plot.height();
    for db in (-72..=0).step_by(12) {
        let y = height(db as f32);
        painter.line_segment(
            [pos2(plot.left(), y), pos2(plot.right(), y)],
            stroke(1.0, mix(WELL, LINE, 0.55)),
        );
        painter.text(
            pos2(plot.left() - 6.0, y),
            Align2::RIGHT_CENTER,
            format!("{db}"),
            FontId::proportional(9.5),
            TEXT_DIM,
        );
    }

    let columns = &state.columns;
    let shown = (state.params.zoom.value().seconds() / state.scope.step_seconds()).max(1.0);
    if columns.iter().all(|column| column.input <= 1e-7) {
        painter.text(
            plot.center(),
            Align2::CENTER_CENTER,
            text.no_sound,
            FontId::proportional(13.0),
            TEXT_DIM,
        );
        return;
    }
    // The newest column sits at the right edge, whatever has been written so far.
    let pixels = plot.width().floor() as usize;
    let per_pixel = shown / pixels as f32;
    let offset = shown - columns.len() as f32;
    let mut kept = Mesh::default();
    let mut taken = Mesh::default();
    let mut outline: Vec<Pos2> = Vec::with_capacity(pixels);
    let mut marks: [Option<f32>; LANES.len()] = [None; LANES.len()];
    let quad = |mesh: &mut Mesh, x: f32, top: f32, bottom: f32, color: Color32| {
        if bottom - top > 0.2 {
            let at = mesh.vertices.len() as u32;
            for corner in [pos2(x, top), pos2(x + 1.0, top), pos2(x + 1.0, bottom), pos2(x, bottom)] {
                mesh.colored_vertex(corner, color);
            }
            mesh.add_triangle(at, at + 1, at + 2);
            mesh.add_triangle(at, at + 2, at + 3);
        }
    };
    let bypassed = state.params.bypass.value();
    for pixel in 0..pixels {
        let from = (pixel as f32 * per_pixel - offset).floor();
        let to = ((pixel + 1) as f32 * per_pixel - offset).ceil();
        let x = plot.left() + pixel as f32;
        if to <= 0.0 {
            continue;
        }
        let slice = &columns[(from.max(0.0) as usize).min(columns.len())..(to as usize).min(columns.len())];
        let Some(loudest) = slice.iter().max_by(|a, b| a.input.total_cmp(&b.input)) else {
            continue;
        };
        let kinds = slice.iter().fold(0, |kinds, column| kinds | column.kinds);
        let input = height(decibels(loudest.input));
        let output = height(decibels(slice.iter().fold(0.0f32, |m, column| m.max(column.output)))).max(input);
        quad(&mut kept, x, output, plot.bottom(), mix(WELL, OUTPUT, 0.42));
        if !bypassed {
            quad(&mut taken, x, input, output, mix(WELL, PARTS[part_of(loudest)], 0.8));
        }
        outline.push(pos2(x + 0.5, output));
        for (lane, (part, bit)) in LANES.iter().enumerate() {
            let y = rect.top() + 8.0 + 7.0 * lane as f32;
            let on = kinds & bit != 0 && !bypassed;
            match (on, marks[lane]) {
                (true, None) => marks[lane] = Some(x),
                (false, Some(start)) => {
                    painter.rect_filled(
                        Rect::from_min_max(pos2(start, y), pos2(x.max(start + 3.0), y + 4.0)),
                        2.0,
                        PARTS[*part],
                    );
                    marks[lane] = None;
                }
                _ => {}
            }
        }
    }
    for (lane, (part, _)) in LANES.iter().enumerate() {
        if let Some(start) = marks[lane] {
            let y = rect.top() + 8.0 + 7.0 * lane as f32;
            painter.rect_filled(
                Rect::from_min_max(pos2(start, y), pos2(plot.right(), y + 4.0)),
                2.0,
                PARTS[*part],
            );
        }
    }
    painter.add(Shape::mesh(kept));
    painter.add(Shape::mesh(taken));
    painter.add(Shape::line(outline, stroke(1.2, OUTPUT)));

    let said = if bypassed {
        Some(text.bypassed)
    } else if state.params.delta.value() {
        Some(text.listening_to_delta)
    } else {
        None
    };
    if let Some(said) = said {
        let place = pos2(plot.right() - 8.0, plot.top() + 6.0);
        let galley = painter.layout_no_wrap(said.to_owned(), FontId::proportional(12.5), FACE);
        let back = Rect::from_min_size(
            place - vec2(galley.size().x + 16.0, 0.0),
            galley.size() + vec2(16.0, 8.0),
        );
        painter.rect_filled(back, 5.0, WARNING);
        painter.galley(back.min + vec2(8.0, 4.0), galley, FACE);
    }
    if let Some(side) = state.scope.lone().filter(|side| *side < 2) {
        let galley = painter.layout_no_wrap(text.centred[side].to_owned(), FontId::proportional(11.5), TEXT);
        let back = Rect::from_min_size(
            pos2(plot.left() + 8.0, plot.bottom() - galley.size().y - 14.0),
            galley.size() + vec2(14.0, 8.0),
        );
        painter.rect_filled(back, 5.0, WELL.gamma_multiply(0.85));
        painter.galley(back.min + vec2(7.0, 4.0), galley, TEXT);
    }
}

/// Wheel notches turned over a control during this frame.
fn wheel_notches(ui: &egui::Ui) -> f32 {
    ui.input(|input| {
        input
            .events
            .iter()
            .map(|event| match event {
                egui::Event::MouseWheel { unit, delta, .. } => match unit {
                    egui::MouseWheelUnit::Line => delta.y,
                    egui::MouseWheelUnit::Point => delta.y / 40.0,
                    egui::MouseWheelUnit::Page => delta.y * 4.0,
                },
                _ => 0.0,
            })
            .sum()
    })
}

/// A knob for a parameter, with its name above and its value under.
#[allow(clippy::too_many_arguments)]
fn knob<P: Param>(
    ui: &mut egui::Ui,
    setter: &ParamSetter,
    param: &P,
    center: Pos2,
    radius: f32,
    color: Color32,
    label: &str,
    tip: &str,
    lit: bool,
) {
    // The scale runs clockwise from the lower left to the lower right.
    const START: f32 = 0.75 * PI;
    const SWEEP: f32 = 1.5 * PI;

    let rect = Rect::from_center_size(center, Vec2::splat(2.0 * radius + 20.0));
    let response = ui.interact(rect, ui.id().with((label, center.x as i32)), Sense::click_and_drag());
    let value = param.unmodulated_normalized_value();
    let fine = ui.input(|input| input.modifiers.shift);

    // Where the drag is on the scale, kept apart from the value: a control that moves by steps
    // would otherwise swallow a slow drag, each small move being rounded back to where it was.
    let place = response.id.with("place");
    if response.drag_started() {
        setter.begin_set_parameter(param);
        ui.data_mut(|data| data.insert_temp(place, value));
    }
    if response.dragged() {
        let delta = -response.drag_delta().y / if fine { 2_000.0 } else { 220.0 };
        if delta != 0.0 {
            let position = ui.data_mut(|data| {
                let position = data.get_temp_mut_or(place, value);
                *position = (*position + delta).clamp(0.0, 1.0);
                *position
            });
            setter.set_parameter_normalized(param, position);
        }
    }
    if response.drag_stopped() {
        setter.end_set_parameter(param);
    }
    if response.double_clicked() {
        setter.begin_set_parameter(param);
        setter.set_parameter_normalized(param, param.default_normalized_value());
        setter.end_set_parameter(param);
    }
    if response.hovered() && !response.dragged() {
        let notches = wheel_notches(ui);
        if notches != 0.0 {
            // A hundredth of the travel per notch, or one step of the control where that is more.
            let plain = param.preview_plain(value);
            let mut travel = if fine { 0.001 } else { 0.01 };
            let mut target = (value + notches.signum() * travel).clamp(0.0, 1.0);
            while param.preview_plain(target) == plain && travel < 1.0 {
                travel *= 1.5;
                target = (value + notches.signum() * travel).clamp(0.0, 1.0);
            }
            setter.begin_set_parameter(param);
            setter.set_parameter_normalized(param, target);
            setter.end_set_parameter(param);
        }
    }
    let active = response.hovered() || response.dragged();
    let response = response.on_hover_text(tip);
    if response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
    }

    let value = param.unmodulated_normalized_value();
    let color = if lit { color } else { mix(color, CARD, 0.65) };
    let ink = if lit { TEXT } else { mix(TEXT, CARD, 0.55) };
    let painter = ui.painter();
    let angle = START + SWEEP * value;
    painter.add(Shape::line(
        arc(center, radius + 6.0, START, START + SWEEP),
        stroke(3.0, WELL),
    ));
    if value > 0.003 {
        painter.add(Shape::line(arc(center, radius + 6.0, START, angle), stroke(3.0, color)));
    }
    painter.circle_filled(center + vec2(0.0, 2.5), radius + 1.0, Color32::from_black_alpha(70));
    painter.circle_filled(center, radius, Color32::from_rgb(62, 67, 80));
    painter.circle_filled(center, radius - 1.5, Color32::from_rgb(40, 44, 54));
    painter.circle_filled(
        center,
        radius - 5.0,
        if active {
            Color32::from_rgb(58, 63, 76)
        } else {
            Color32::from_rgb(50, 55, 67)
        },
    );
    painter.line_segment(
        [polar(center, radius * 0.34, angle), polar(center, radius - 3.0, angle)],
        stroke(2.5, if active { color } else { ink }),
    );
    painter.text(
        center - vec2(0.0, radius + 21.0),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(10.5),
        TEXT_DIM,
    );
    painter.text(
        center + vec2(0.0, radius + 21.0),
        Align2::CENTER_CENTER,
        param.normalized_value_to_string(value, true),
        FontId::proportional(12.5),
        if active { color } else { ink },
    );
}

/// How many times `bit` comes on in the columns.
fn times(columns: &[Column], bit: u8) -> usize {
    let mut count = 0;
    let mut last = true;
    for column in columns {
        let on = column.kinds & bit != 0;
        if on && !last {
            count += 1;
        }
        last = on;
    }
    count
}

fn cards(ui: &mut egui::Ui, setter: &ParamSetter, state: &mut State, full: Rect) {
    let text = state.text;
    let params = state.params.clone();
    let parts: [(&BoolParam, &FloatParam); 7] = [
        (&params.low_cut_on, &params.low_cut),
        (&params.noise_on, &params.noise),
        (&params.click_on, &params.click),
        (&params.pop_on, &params.pop),
        (&params.sibilance_on, &params.sibilance),
        (&params.breath_on, &params.breath),
        (&params.gap_on, &params.gap),
    ];
    let width = (full.width() - 2.0 * MARGIN - 6.0 * CARD_GAP) / 7.0;
    let columns = &state.columns;
    // What each part is doing right now: the deepest of the last moments.
    let recent = &columns[columns
        .len()
        .saturating_sub((HOLD_SECONDS / state.scope.step_seconds()) as usize)..];
    let deepest = |gain: &dyn Fn(&Column) -> f32| recent.iter().fold(0.0f32, |m, column| m.min(gain(column)));
    let working = !params.bypass.value();
    for (index, (on, amount)) in parts.into_iter().enumerate() {
        let rect = Rect::from_min_max(
            pos2(
                full.left() + MARGIN + index as f32 * (width + CARD_GAP),
                full.top() + CARDS_TOP,
            ),
            pos2(
                full.left() + MARGIN + index as f32 * (width + CARD_GAP) + width,
                full.top() + CARDS_BOTTOM,
            ),
        );
        let lit = on.value();
        let color = PARTS[index];
        ui.painter().rect_filled(rect, 8.0, CARD);

        // The title is the switch.
        let title = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + 34.0));
        let response = ui
            .interact(title, ui.id().with(("part", index)), Sense::click())
            .on_hover_text(format!("{}\n\n{}", text.part_tips[index], text.on_tip));
        if response.clicked() {
            set(setter, on, !lit);
        }
        let painter = ui.painter();
        let lamp = pos2(rect.left() + 16.0, title.center().y);
        painter.circle_filled(lamp, 5.0, if lit { color } else { WELL });
        painter.circle_stroke(
            lamp,
            5.0,
            stroke(1.0, if lit { color } else { mix(LINE, TEXT_DIM, 0.4) }),
        );
        painter.text(
            pos2(lamp.x + 12.0, title.center().y),
            Align2::LEFT_CENTER,
            text.parts[index],
            FontId::proportional(10.5),
            if response.hovered() {
                TEXT
            } else if lit {
                mix(TEXT, color, 0.35)
            } else {
                TEXT_DIM
            },
        );

        knob(
            ui,
            setter,
            amount,
            pos2(rect.center().x, rect.top() + 102.0),
            27.0,
            color,
            text.knobs[index],
            text.knob_tips[index],
            lit,
        );

        // What it is doing, and how often it found something in what is shown.
        let (gain, bit): (Option<f32>, Option<u8>) = match index {
            NOISE => (Some(deepest(&|c| c.noise_db)), None),
            CLICKS => (None, Some(kind::CLICK)),
            POPS => (Some(deepest(&|c| c.pop_db)), Some(kind::POP)),
            SIBILANTS => (Some(deepest(&|c| c.sibilance_db)), Some(kind::SIBILANT)),
            BREATHS => (
                Some(deepest(&|c| if c.kinds & kind::BREATH != 0 { c.gain_db } else { 0.0 })),
                Some(kind::BREATH),
            ),
            GAPS => (
                Some(deepest(&|c| if c.kinds & kind::GAP != 0 { c.gain_db } else { 0.0 })),
                None,
            ),
            _ => (None, None),
        };
        let painter = ui.painter();
        let bottom = rect.bottom() - 18.0;
        if let Some(gain) = gain {
            let at_work = lit && working && gain < -0.25;
            // A bar that fills with the gain taken off, up to what the knob allows.
            let bar = Rect::from_min_max(
                pos2(rect.left() + 14.0, bottom - 2.0),
                pos2(
                    rect.right() - 14.0 - if bit.is_some() { 30.0 } else { 0.0 },
                    bottom + 2.0,
                ),
            );
            painter.rect_filled(bar, 2.0, WELL);
            if at_work {
                let share = (-gain / amount.value().max(0.5)).clamp(0.0, 1.0);
                painter.rect_filled(
                    Rect::from_min_size(bar.min, vec2(bar.width() * share, bar.height())),
                    2.0,
                    color,
                );
            }
            painter.text(
                pos2(bar.left(), bottom - 14.0),
                Align2::LEFT_CENTER,
                if at_work {
                    format!("{:.1} dB", (gain * 2.0).round() / 2.0)
                } else {
                    "–".to_owned()
                },
                FontId::proportional(11.0),
                if at_work { color } else { TEXT_DIM },
            );
        }
        if let Some(bit) = bit {
            let count = if lit && working { times(columns, bit) } else { 0 };
            painter.text(
                pos2(rect.right() - 14.0, if gain.is_some() { bottom } else { bottom - 6.0 }),
                Align2::RIGHT_CENTER,
                text.found.replace("{count}", &count.to_string()),
                FontId::proportional(if gain.is_some() { 11.0 } else { 13.0 }),
                if count > 0 { color } else { TEXT_DIM },
            );
        }
    }
}
