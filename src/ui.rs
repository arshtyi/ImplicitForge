use crate::stamp_controls::Field;
use implicit_forge::resample;
use implicit_forge::scene::{
    DEMO_COUNT, Stamp, StampAxis, StampOp, StampShape, catalog_page as catalog_scenes,
};

use crate::text::{TextRenderer, TextSurface};
use crate::ui_worker::{Backend, Image};
use winit::window::ResizeDirection;

const INK: u32 = 0x172123;
const PAPER: u32 = 0xf2efe7;
const PANEL: u32 = 0xe3e3d8;
const TEAL: u32 = 0x14695e;
const MINT: u32 = 0x91d5b9;
const MUTED: u32 = 0x536263;
const RULE: u32 = 0xc0c8be;
const ERROR: u32 = 0xb52b32;
const PANEL_W: usize = 256;
const INSET: usize = 16;
const TRACK_W: usize = PANEL_W - 2 * INSET;
const HALF_W: usize = (TRACK_W - 4) / 2;
const CAPTION: usize = 15;
const BODY: usize = 18;

#[derive(Clone, Copy)]
pub struct Layout {
    pub width: usize,
    pub height: usize,
    scale: f64,
    pub view_width: usize,
    top: usize,
    bottom: usize,
}

impl Layout {
    pub fn new(w: u32, h: u32, dpi: f64) -> Self {
        let width = w as usize;
        let height = h as usize;
        let scale = dpi
            .clamp(0.5, 8.)
            .min(width.max(1) as f64 / 760.)
            .min(height.max(1) as f64 / 492.);
        let view_width = width.saturating_sub((PANEL_W as f64 * scale).round() as usize);
        Self {
            width,
            height,
            scale,
            view_width,
            top: ((40. * scale).round() as usize).min(height),
            bottom: height.saturating_sub((32. * scale).round() as usize),
        }
    }

    fn px(self, logical: usize) -> usize {
        (logical as f64 * self.scale).round() as usize
    }

    pub fn target(self) -> [u32; 2] {
        let w = self.view_width.max(1) as f64;
        let h = self.bottom.saturating_sub(self.top).max(1) as f64;
        let shrink = (1440. / w).min(1080. / h).min(1.);
        [w, h].map(|v| (v * shrink).round().max(1.) as u32)
    }

    pub fn hit(
        self,
        [x, y]: [f64; 2],
        editor: Editor,
        own_frame: bool,
        stamp: Stamp,
        parameter_count: usize,
        catalog_page: usize,
    ) -> Option<Hit> {
        if !(0.0..self.width as f64).contains(&x) || !(0.0..self.height as f64).contains(&y) {
            return None;
        }
        if own_frame {
            let edge = self.px(4) as f64;
            let west = x < edge;
            let east = x >= self.width as f64 - edge;
            let north = y < edge;
            let south = y >= self.height as f64 - edge;
            let direction = match (west, east, north, south) {
                (true, _, true, _) => Some(ResizeDirection::NorthWest),
                (_, true, true, _) => Some(ResizeDirection::NorthEast),
                (true, _, _, true) => Some(ResizeDirection::SouthWest),
                (_, true, _, true) => Some(ResizeDirection::SouthEast),
                (true, _, _, _) => Some(ResizeDirection::West),
                (_, true, _, _) => Some(ResizeDirection::East),
                (_, _, true, _) => Some(ResizeDirection::North),
                (_, _, _, true) => Some(ResizeDirection::South),
                _ => None,
            };
            if let Some(direction) = direction {
                return Some(Hit::Resize(direction));
            }
        }
        if x < self.view_width as f64 {
            if own_frame && y < self.top as f64 {
                let from_right = self.view_width - x as usize;
                return Some(if from_right <= self.px(36) {
                    Hit::Close
                } else if from_right <= self.px(72) {
                    Hit::Maximize
                } else if from_right <= self.px(108) {
                    Hit::Minimize
                } else {
                    Hit::Title
                });
            }
            return (y >= self.top as f64 && y < self.bottom as f64).then_some(Hit::View);
        }
        let x = x as usize - self.view_width;
        let y = y as usize;
        let contains = |control: Hit| {
            let [cx, cy, w, h] = control.bounds(editor);
            (self.px(cx)..self.px(cx + w)).contains(&x)
                && (self.px(cy)..self.px(cy + h)).contains(&y)
        };
        let fixed = [
            Hit::Cpu,
            Hit::Gpu,
            Hit::Mode,
            Hit::Heatmap,
            Hit::Editor(Editor::Scene),
            Hit::Editor(Editor::Tool),
        ];
        fixed
            .into_iter()
            .chain(
                match editor {
                    Editor::Scene => &[Hit::Page(0), Hit::Page(1)][..],
                    Editor::Tool | Editor::Place => &[
                        Hit::EnableStamp,
                        Hit::Shape,
                        Hit::Axis,
                        Hit::Fields,
                        Hit::Operation,
                        Hit::Apply,
                        Hit::Undo,
                    ][..],
                }
                .iter()
                .copied(),
            )
            .chain(
                (0..if editor == Editor::Scene {
                    catalog_scenes(catalog_page).len()
                } else {
                    0
                })
                    .map(move |slot| Hit::Scene {
                        page: catalog_page,
                        slot,
                    }),
            )
            .chain((0..editor.sliders(stamp, parameter_count)).map(Hit::Numeric))
            .chain((0..editor.sliders(stamp, parameter_count)).map(Hit::Slider))
            .find(|&hit| contains(hit))
    }

    pub fn knob(self, x: f64) -> f32 {
        let start = self.view_width + self.px(INSET);
        let width = self.px(INSET + TRACK_W) - self.px(INSET);
        ((x - start as f64) / width.max(1) as f64).clamp(0., 1.) as f32
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Editor {
    Scene,
    Tool,
    Place,
}

impl Editor {
    pub fn sliders(self, stamp: Stamp, parameter_count: usize) -> usize {
        match self {
            Self::Scene => parameter_count.min(3),
            Self::Place => 3,
            Self::Tool => Field::dimensions(stamp).len(),
        }
    }

    pub fn field(self, stamp: Stamp, index: usize) -> Field {
        match self {
            Self::Tool => Field::dimensions(stamp)[index],
            Self::Place => Field::Center(index),
            Self::Scene => unreachable!("scene parameters use the preset ranges"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    View,
    Scene { page: usize, slot: usize },
    Title,
    Minimize,
    Maximize,
    Close,
    Resize(ResizeDirection),
    Editor(Editor),
    Slider(usize),
    Numeric(usize),
    Cpu,
    Gpu,
    Mode,
    Heatmap,
    EnableStamp,
    Shape,
    Operation,
    Axis,
    Fields,
    Apply,
    Undo,
    Page(usize),
}

impl Hit {
    // Panel-local logical pixels. Paint and pointer dispatch use the same edges.
    fn bounds(self, editor: Editor) -> [usize; 4] {
        let left = |y, h| [INSET, y, HALF_W, h];
        let right = |y, h| [INSET + HALF_W + 4, y, HALF_W, h];
        let row = |y, h| [INSET, y, TRACK_W, h];
        match self {
            Self::Cpu => left(12, 28),
            Self::Gpu => right(12, 28),
            Self::Mode => left(44, 24),
            Self::Heatmap => right(44, 24),
            Self::Editor(Editor::Scene) => left(106, 26),
            Self::Editor(Editor::Tool | Editor::Place) => right(106, 26),
            Self::Scene { slot, .. } => row(159 + slot * 17, 16),
            Self::EnableStamp => left(142, 26),
            Self::Axis => right(142, 26),
            Self::Shape => left(174, 26),
            Self::Operation => right(174, 26),
            Self::Fields => row(206, 26),
            Self::Numeric(i) => {
                let slider_y = match editor {
                    Editor::Scene => 351 + i * 38,
                    Editor::Tool | Editor::Place => 242 + i * 38,
                };
                [INSET + TRACK_W - 56, slider_y - 1, 56, 18]
            }
            Self::Slider(i) => {
                let mut bounds = row(
                    match editor {
                        Editor::Scene => 351 + i * 38,
                        Editor::Tool | Editor::Place => 242 + i * 38,
                    },
                    34,
                );
                bounds[1] += 18;
                bounds[3] -= 18;
                bounds
            }
            Self::Apply => left(435, 26),
            Self::Undo => right(435, 26),
            Self::Page(0) => left(137, 18),
            Self::Page(_) => right(137, 18),
            Self::View
            | Self::Title
            | Self::Minimize
            | Self::Maximize
            | Self::Close
            | Self::Resize(_) => unreachable!("not a panel control"),
        }
    }
}

pub struct Panel<'a> {
    pub names: [&'a str; DEMO_COUNT],
    pub selected: usize,
    pub parameter_names: [&'a str; 3],
    pub catalog_page: usize,
    pub numeric_hint: Option<(f32, f32)>,
    pub parameter_count: usize,
    pub values: [f32; 3],
    pub numeric_values: &'a [String],
    pub numeric_field: Option<usize>,
    pub numeric_invalid: bool,
    pub editor: Editor,
    pub active_slider: usize,
    pub stamp: Stamp,
    pub stamp_enabled: bool,
    pub applied: usize,
    pub can_apply: bool,
    pub can_preview: bool,
    pub backend: Backend,
    pub heatmap: bool,
    pub adapter: &'a str,
    pub gpu_requested: bool,
    pub own_frame: bool,
    pub gpu_allowed: bool,
    pub image: Option<&'a Image>,
}

struct Canvas<'a> {
    pixels: &'a mut [u32],
    layout: Layout,
    font: &'a mut TextRenderer,
}

impl Canvas<'_> {
    // Coordinates are physical pixels. Clip spans before indexing, including on
    // compositors that temporarily give us a window smaller than its minimum.
    fn rect(&mut self, x: usize, y: usize, w: usize, h: usize, color: u32) {
        let x1 = (x + w).min(self.layout.width);
        if x >= x1 {
            return;
        }
        for row in y..(y + h).min(self.layout.height) {
            let start = row * self.layout.width;
            self.pixels[start + x..start + x1].fill(color);
        }
    }

    fn label(&mut self, origin: [usize; 2], right: usize, size: usize, color: u32, value: &str) {
        let l = self.layout;
        let surface = TextSurface {
            pixels: self.pixels,
            stride: l.width,
            clip: [right.min(l.width), l.height],
        };
        self.font
            .draw(surface, origin, size as f32 * l.scale as f32, color, value);
    }

    fn panel_rect(&mut self, x: usize, y: usize, w: usize, h: usize, color: u32) {
        let l = self.layout;
        self.rect(
            l.view_width + l.px(x),
            l.px(y),
            l.px(x + w) - l.px(x),
            l.px(y + h) - l.px(y),
            color,
        );
    }

    fn panel_text(&mut self, x: usize, y: usize, size: usize, color: u32, value: &str) {
        let l = self.layout;
        self.label(
            [l.view_width + l.px(x), l.px(y)],
            l.width.saturating_sub(l.px(8)),
            size,
            color,
            value,
        );
    }

    fn button(&mut self, hit: Hit, editor: Editor, text: &str, active: bool, enabled: bool) {
        let [x, y, w, h] = hit.bounds(editor);
        let (bg, fg) = match (enabled, active) {
            (false, _) => (RULE, MUTED),
            (true, true) => (TEAL, PAPER),
            (true, false) => (PAPER, INK),
        };
        self.panel_rect(x, y, w, h, bg);
        let l = self.layout;
        let label_size = h.min(17);
        self.label(
            [l.view_width + l.px(x + 7), l.px(y + (h - label_size) / 2)],
            l.view_width + l.px(x + w - 3),
            label_size,
            fg,
            text,
        );
    }

    fn slider(&mut self, editor: Editor, index: usize, name: &str, knob: f32, active: bool) {
        let [x, track_y, w, _] = Hit::Slider(index).bounds(editor);
        let y = track_y - 18;
        let l = self.layout;
        let right = l.view_width + l.px(x + w);
        self.label(
            [l.view_width + l.px(x), l.px(y)],
            right.saturating_sub(l.px(60)),
            BODY,
            INK,
            name,
        );
        let filled = (w as f32 * knob.clamp(0., 1.)).round() as usize;
        self.panel_rect(x, y + 24, w, 3, RULE);
        self.panel_rect(x, y + 24, filled, 3, if active { TEAL } else { MUTED });
        self.panel_rect(
            x + filled - 3,
            y + 20,
            6,
            11,
            if active { TEAL } else { INK },
        );
    }

    fn numeric(&mut self, editor: Editor, index: usize, value: &str, focused: bool, invalid: bool) {
        let [x, y, w, h] = Hit::Numeric(index).bounds(editor);
        let error = focused && invalid;
        self.panel_rect(
            x,
            y,
            w,
            h,
            if error {
                0xf5c4c6
            } else if focused {
                MINT
            } else {
                PAPER
            },
        );
        let l = self.layout;
        self.label(
            [l.view_width + l.px(x + 4), l.px(y + (h - 15) / 2)],
            l.view_width + l.px(x + w - 3),
            CAPTION,
            if error {
                ERROR
            } else if focused {
                TEAL
            } else {
                INK
            },
            value,
        );
    }

    fn scene_image(&mut self, image: &Image) {
        let l = self.layout;
        let height = l.bottom.saturating_sub(l.top);
        if height > 0 && l.view_width > 0 {
            resample::blit(
                &image.pixels,
                image.size.map(|v| v as usize),
                &mut self.pixels[l.top * l.width..],
                [l.view_width, height],
                l.width,
            );
        }
    }
}

pub fn paint(pixels: &mut [u32], l: Layout, font: &mut TextRenderer, panel: Panel<'_>) {
    font.set_dpi(l.scale as f32);
    // Softbuffer may return an older frame after a resize/fullscreen transition.
    // Clear physical pixels, including rounding gaps and empty view margins.
    pixels.fill(INK);
    let mut c = Canvas {
        pixels,
        layout: l,
        font,
    };
    let title = "ImplicitForge";
    c.label([l.px(INSET), l.px(6)], l.view_width, 27, PAPER, title);
    let title_end = l.px(INSET) + c.font.width(title, 27. * l.scale as f32).ceil() as usize;
    let title_right = if panel.own_frame {
        // Match the 36-pixel native-window action targets in Layout::hit.
        let span = l.px(36);
        let start = l.view_width.saturating_sub(3 * span);
        let mut icon = |button: usize, x: usize, y: usize, w: usize, h: usize| {
            c.rect(
                start + button * span + l.px(x),
                l.px(y),
                l.px(w).max(1),
                l.px(h).max(1),
                PAPER,
            );
        };
        icon(0, 13, 24, 10, 1);
        icon(1, 12, 14, 12, 1);
        icon(1, 12, 25, 12, 1);
        icon(1, 12, 15, 1, 10);
        icon(1, 23, 15, 1, 10);
        for i in 0..11 {
            icon(2, 13 + i, 15 + i, 1, 1);
            icon(2, 23 - i, 15 + i, 1, 1);
        }
        start
    } else {
        l.view_width
    };
    c.label(
        [title_end + l.px(20), l.px(12)],
        title_right.saturating_sub(l.px(8)),
        BODY,
        MINT,
        panel.names[panel.selected],
    );

    if let Some(image) = panel.image {
        c.scene_image(image);
        let stats = format!(
            "{}   {} x {}   {:.1} ms",
            image.stage.label(),
            image.size[0],
            image.size[1],
            image.elapsed.as_secs_f64() * 1000.
        );
        c.label(
            [l.px(INSET), l.bottom + l.px(7)],
            l.view_width,
            17,
            PAPER,
            &stats,
        );
        if image.heatmap && l.view_width >= l.px(560) {
            let x = l.view_width - l.px(315);
            for (i, (_, color)) in implicit_forge::render::HEAT_BINS.iter().enumerate() {
                c.rect(
                    x + l.px(14 * i),
                    l.bottom + l.px(9),
                    l.px(14),
                    l.px(12),
                    *color,
                );
            }
            c.label(
                [x + l.px(120), l.bottom + l.px(7)],
                l.view_width,
                15,
                PAPER,
                "0 - 8192+ calls / pixel",
            );
        }
    } else {
        c.rect(
            0,
            l.top,
            l.view_width,
            l.bottom.saturating_sub(l.top),
            0x243133,
        );
        c.label(
            [l.px(INSET), l.top + l.px(16)],
            l.view_width,
            BODY,
            MINT,
            "Rendering preview...",
        );
    }

    c.rect(l.view_width, 0, l.width - l.view_width, l.height, PANEL);
    let editor = panel.editor;
    let gpu_active = matches!(panel.backend, Backend::Gpu | Backend::Software);
    let gpu_label = if !panel.gpu_allowed {
        "GPU  disabled"
    } else if gpu_active {
        "GPU  active"
    } else if panel.gpu_requested {
        "GPU  pending"
    } else {
        "GPU"
    };
    c.button(
        Hit::Cpu,
        editor,
        if gpu_active { "CPU" } else { "CPU  active" },
        !gpu_active,
        true,
    );
    c.button(Hit::Gpu, editor, gpu_label, gpu_active, panel.gpu_allowed);
    let mode = match panel.backend {
        Backend::CpuPruned => "Pruned",
        Backend::CpuBaseline => "Full tree",
        Backend::Gpu => "GPU / WGSL",
        Backend::Software => "Soft / WGSL",
    };
    c.button(Hit::Mode, editor, mode, false, !gpu_active);
    c.button(Hit::Heatmap, editor, "Cost map", panel.heatmap, true);
    let mut rest = panel.adapter;
    for y in [73, 91] {
        let (line, tail) = c
            .font
            .wrap_line(rest, 16. * l.scale as f32, l.px(TRACK_W) as f32);
        c.panel_text(INSET, y, 16, MUTED, line);
        rest = tail;
    }
    if let Some(image) = panel
        .image
        .filter(|im| im.heatmap && !panel.adapter.starts_with("Adapter unavailable:"))
    {
        c.panel_rect(INSET, 71, TRACK_W, 34, PANEL);
        c.panel_text(
            INSET,
            74,
            16,
            MUTED,
            &format!("{} primitive calls", image.evals),
        );
        c.panel_text(
            INSET,
            91,
            15,
            MUTED,
            &format!("{} march steps", image.steps),
        );
    }
    c.button(
        Hit::Editor(Editor::Scene),
        editor,
        "Scene",
        editor == Editor::Scene,
        true,
    );
    c.button(
        Hit::Editor(Editor::Tool),
        editor,
        "Stamp tool",
        editor != Editor::Scene,
        true,
    );
    match editor {
        Editor::Scene => {
            for (page, label) in ["Menu 1", "Menu 2"].into_iter().enumerate() {
                c.button(
                    Hit::Page(page),
                    editor,
                    label,
                    page == panel.catalog_page,
                    true,
                );
            }
            for (slot, &index) in catalog_scenes(panel.catalog_page).iter().enumerate() {
                c.button(
                    Hit::Scene {
                        page: panel.catalog_page,
                        slot,
                    },
                    editor,
                    panel.names[index],
                    index == panel.selected,
                    true,
                );
            }
            if panel.parameter_count == 0 {
                c.panel_text(INSET, 335, CAPTION, MUTED, "Build with the Stamp tool");
            } else {
                c.panel_text(INSET, 335, CAPTION, MUTED, "Geometry (%)");
            }
            for i in 0..panel.parameter_count.min(3) {
                c.slider(
                    editor,
                    i,
                    panel.parameter_names[i],
                    panel.values[i],
                    i == panel.active_slider,
                );
                c.numeric(
                    editor,
                    i,
                    &panel.numeric_values[i],
                    panel.numeric_field == Some(i),
                    panel.numeric_invalid,
                );
            }
        }
        Editor::Tool | Editor::Place => {
            let stamp = panel.stamp;
            let enabled = panel.stamp_enabled;
            let shape = stamp.shape.label();
            let operation = match stamp.op {
                StampOp::Union => "Union",
                StampOp::Subtract => "Subtract",
                StampOp::Intersect => "Intersect",
                StampOp::SmoothSubtract => "Smooth cut",
                StampOp::Smooth => "Smooth",
            };
            c.button(
                Hit::EnableStamp,
                editor,
                if enabled { "Preview on" } else { "Preview off" },
                enabled,
                panel.can_preview,
            );
            let axis = match stamp.axis {
                StampAxis::X => "Axis X",
                StampAxis::Y => "Axis Y",
                StampAxis::Z => "Axis Z",
            };
            c.button(
                Hit::Axis,
                editor,
                axis,
                false,
                stamp.shape != StampShape::Sphere,
            );
            c.button(Hit::Shape, editor, &format!("{shape}   ›"), false, true);
            c.button(
                Hit::Operation,
                editor,
                &format!("{operation}   ›"),
                false,
                true,
            );
            let section = if editor == Editor::Place {
                "Position   ›"
            } else {
                "Dimensions   ›"
            };
            c.button(Hit::Fields, editor, section, false, true);
            for i in 0..editor.sliders(stamp, panel.parameter_count) {
                let field = editor.field(stamp, i);
                c.slider(
                    editor,
                    i,
                    field.label(),
                    field.fraction(stamp),
                    i == panel.active_slider,
                );
                c.numeric(
                    editor,
                    i,
                    &panel.numeric_values[i],
                    panel.numeric_field == Some(i),
                    panel.numeric_invalid,
                );
            }
            c.button(Hit::Apply, editor, "Apply", false, panel.can_apply);
            c.button(
                Hit::Undo,
                editor,
                &format!("Undo  ·  {} kept", panel.applied),
                false,
                panel.applied > 0,
            );
        }
    }
    if let Some((lo, hi)) = panel.numeric_hint {
        c.panel_text(
            INSET,
            466,
            CAPTION,
            if panel.numeric_invalid { ERROR } else { MUTED },
            &format!("Range: {lo} to {hi}"),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn viewport_is_native_until_capped() {
        assert_eq!(Layout::new(1008, 600, 1.).target(), [752, 528]);
        assert_eq!(Layout::new(973, 541, 1.).target(), [717, 469]);
        assert_eq!(Layout::new(1260, 750, 1.25).target(), [940, 660]);
        assert_eq!(Layout::new(1, 1, 1.).target(), [1, 1]);
        for (w, h, dpi) in [(2016, 1200, 2.), (7680, 4320, 1.), (1800, 3840, 1.5)] {
            let l = Layout::new(w, h, dpi);
            let [rw, rh] = l.target();
            assert!(rw <= 1440 && rh <= 1080 && (rw == 1440 || rh == 1080));
            let source_ratio = l.view_width as f64 / (l.bottom - l.top) as f64;
            assert!((rw as f64 - rh as f64 * source_ratio).abs() <= source_ratio.max(1.) * 0.51);
        }
    }

    #[test]
    fn pointer_matches_drawn_edges_at_fractional_dpi() {
        for dpi in [1., 1.25, 1.5, 2.] {
            let stamp = Stamp {
                shape: StampShape::Box,
                op: StampOp::SmoothSubtract,
                ..Default::default()
            };
            for editor in [Editor::Scene, Editor::Tool, Editor::Place] {
                let l = Layout::new((760. * dpi) as u32, (492. * dpi) as u32, dpi);
                let mut hits = vec![
                    Hit::Cpu,
                    Hit::Gpu,
                    Hit::Mode,
                    Hit::Heatmap,
                    Hit::Editor(Editor::Scene),
                    Hit::Editor(Editor::Tool),
                ];
                hits.extend((0..editor.sliders(stamp, 3)).map(Hit::Slider));
                hits.extend((0..editor.sliders(stamp, 3)).map(Hit::Numeric));
                match editor {
                    Editor::Scene => {
                        hits.extend((0..2).flat_map(|page| {
                            (0..catalog_scenes(page).len())
                                .map(move |slot| Hit::Scene { page, slot })
                        }));
                        hits.extend([Hit::Page(0), Hit::Page(1)]);
                    }
                    Editor::Tool | Editor::Place => hits.extend([
                        Hit::Axis,
                        Hit::Fields,
                        Hit::EnableStamp,
                        Hit::Shape,
                        Hit::Operation,
                        Hit::Apply,
                        Hit::Undo,
                    ]),
                }
                if editor == Editor::Scene {
                    for slot in 4..10 {
                        let [x, y, _, _] = (Hit::Scene { page: 1, slot }).bounds(editor);
                        assert_eq!(
                            l.hit(
                                [(l.view_width + l.px(x + 1)) as f64, l.px(y + 1) as f64],
                                editor,
                                false,
                                stamp,
                                3,
                                1,
                            ),
                            None,
                        );
                    }
                }
                for hit in hits {
                    let page = if let Hit::Scene { page, .. } = hit {
                        page
                    } else {
                        0
                    };
                    let [x, y, w, h] = hit.bounds(editor);
                    let left = l.view_width + l.px(x);
                    let right = l.view_width + l.px(x + w);
                    assert_eq!(
                        l.hit([left as f64, l.px(y) as f64], editor, false, stamp, 3, page),
                        Some(hit)
                    );
                    assert_eq!(
                        l.hit(
                            [(right - 1) as f64, (l.px(y + h) - 1) as f64],
                            editor,
                            false,
                            stamp,
                            3,
                            page
                        ),
                        Some(hit)
                    );
                    assert_eq!(
                        l.hit(
                            [right as f64, l.px(y) as f64],
                            editor,
                            false,
                            stamp,
                            3,
                            page
                        ),
                        None
                    );
                }
                assert_eq!(l.hit([1., 1.], editor, false, stamp, 3, 0), None);
                if editor == Editor::Scene {
                    let [x, y, _, _] = Hit::Numeric(0).bounds(editor);
                    assert_eq!(
                        l.hit(
                            [(l.view_width + l.px(x + 1)) as f64, l.px(y + 1) as f64],
                            editor,
                            false,
                            stamp,
                            0,
                            0
                        ),
                        None
                    );
                }
                assert_eq!(
                    l.hit(
                        [l.px(24) as f64, l.px(20) as f64],
                        editor,
                        true,
                        stamp,
                        3,
                        0
                    ),
                    Some(Hit::Title)
                );
                assert_eq!(
                    l.hit(
                        [(l.view_width - l.px(18)) as f64, l.px(20) as f64],
                        editor,
                        true,
                        stamp,
                        3,
                        0
                    ),
                    Some(Hit::Close)
                );
                assert_eq!(
                    l.hit([1., l.top as f64], editor, false, stamp, 3, 0),
                    Some(Hit::View)
                );
            }
            let l = Layout::new((760. * dpi) as u32, (492. * dpi) as u32, dpi);
            assert_eq!(l.knob((l.view_width + l.px(INSET)) as f64), 0.);
            assert_eq!(l.knob((l.view_width + l.px(INSET + TRACK_W)) as f64), 1.);
        }
    }

    #[test]
    fn paint_replaces_dirty_pixels_across_resizes_and_pages() {
        let Ok(mut font) = TextRenderer::new() else {
            return;
        };
        let image = Image {
            pixels: vec![MINT],
            size: [1, 1],
            stage: crate::ui_worker::Stage::Preview,
            backend: Backend::CpuPruned,
            heatmap: true,
            evals: 314,
            steps: 42,
            elapsed: std::time::Duration::ZERO,
        };
        for (w, h, dpi) in [(1547, 941, 1.25), (760, 492, 1.), (33, 17, 2.), (1, 1, 1.)] {
            let l = Layout::new(w, h, dpi);
            let dirty = 0xdeadbeef;
            let mut pixels = vec![dirty; l.width * l.height];
            for editor in [Editor::Scene, Editor::Tool] {
                pixels.fill(dirty);
                paint(
                    &mut pixels,
                    l,
                    &mut font,
                    Panel {
                        names: ["Scene"; DEMO_COUNT],
                        selected: 0,
                        parameter_names: ["Parameter"; 3],
                        catalog_page: 0,
                        numeric_hint: None,
                        parameter_count: 3,
                        values: [0., 0.5, 1.],
                        numeric_values: &[
                            "0.00".into(),
                            "0.50".into(),
                            "1.00".into(),
                            "0".into(),
                            "0".into(),
                        ],
                        numeric_field: None,
                        numeric_invalid: false,
                        editor,
                        active_slider: 0,
                        stamp: Stamp::default(),
                        stamp_enabled: false,
                        applied: 0,
                        can_apply: false,
                        can_preview: true,
                        backend: image.backend,
                        heatmap: true,
                        gpu_requested: false,
                        gpu_allowed: false,
                        adapter: "Disabled",
                        own_frame: true,
                        image: (editor == Editor::Tool).then_some(&image),
                    },
                );
                assert!(!pixels.contains(&dirty));
            }
        }
    }
}
