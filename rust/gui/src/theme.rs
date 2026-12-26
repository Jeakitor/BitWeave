//! Every colour, size, font and picture of the program. To change how it looks, change this file.
//! `assets/README.md` tells how to add your own pictures.

use std::sync::Arc;

use eframe::egui::{
    self, Color32, ColorImage, Context, CornerRadius, FontData, FontDefinitions, FontFamily,
    FontId, IconData, Margin, Shadow, Stroke, TextStyle, TextureHandle, TextureOptions, Theme,
    Vec2, ViewportBuilder, Visuals, vec2,
};

// ---------- pictures ----------
// To use one, replace `None` by `Some(include_bytes!("../assets/NAME.png"))`.

/// In the title bar and the task bar.
const WINDOW_ICON: Option<&[u8]> = None;
/// Above the text of the drop area.
const DROP_PICTURE: Option<&[u8]> = None;
/// In front of the text of a button. They get the colour of the text.
const ICON_ADD_FILES: Option<&[u8]> = None;
const ICON_ADD_FOLDER: Option<&[u8]> = None;
const ICON_OPEN: Option<&[u8]> = None;
const ICON_COMPRESS: Option<&[u8]> = None;
const ICON_EXTRACT: Option<&[u8]> = None;

pub const DROP_PICTURE_SIZE: Vec2 = vec2(160.0, 160.0);
pub const BUTTON_ICON_SIZE: Vec2 = vec2(18.0, 18.0);

/// The pictures, ready to draw.
#[derive(Default, Clone)]
pub struct Art {
    pub drop: Option<TextureHandle>,
    pub add_files: Option<TextureHandle>,
    pub add_folder: Option<TextureHandle>,
    pub open: Option<TextureHandle>,
    pub compress: Option<TextureHandle>,
    pub extract: Option<TextureHandle>,
}

impl Art {
    pub fn load(ctx: &Context) -> Art {
        let picture = |png: Option<&[u8]>| png.map(|png| texture(ctx, png));
        Art {
            drop: picture(DROP_PICTURE),
            add_files: picture(ICON_ADD_FILES),
            add_folder: picture(ICON_ADD_FOLDER),
            open: picture(ICON_OPEN),
            compress: picture(ICON_COMPRESS),
            extract: picture(ICON_EXTRACT),
        }
    }
}

/// `png` is part of the program, so a broken one is noticed at the first start.
pub fn texture(ctx: &Context, png: &[u8]) -> TextureHandle {
    let IconData {
        rgba,
        width,
        height,
    } = icon(png);
    let image = ColorImage::from_rgba_unmultiplied([width as usize, height as usize], &rgba);
    let options = TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear));
    ctx.load_texture("picture", image, options)
}

fn icon(png: &[u8]) -> IconData {
    eframe::icon_data::from_png_bytes(png).expect("the pictures are PNG files")
}

// ---------- the window ----------

pub fn window() -> eframe::NativeOptions {
    eframe::NativeOptions {
        viewport: ViewportBuilder::default()
            .with_title("BitWeave")
            .with_app_id("bitweave")
            .with_inner_size([820.0, 600.0])
            .with_min_inner_size([640.0, 480.0])
            // without one of our own, the standard icon of the system
            .with_icon(WINDOW_ICON.map(icon).unwrap_or_default()),
        renderer: eframe::Renderer::Glow,
        centered: true,
        ..Default::default()
    }
}

// ---------- sizes ----------

pub const MARGIN: i8 = 20;
/// Around the buttons at the bottom and the title at the top.
pub const BAR_MARGIN: Margin = Margin::symmetric(MARGIN, 14);
/// Between things that belong together, and between groups.
pub const GAP: f32 = 8.0;
pub const WIDE_GAP: f32 = 16.0;
pub const ROUND: u8 = 5;
/// One line of a list.
pub const ROW: f32 = 26.0;
/// Left and right of the text in a list.
pub const CELL: f32 = 10.0;
/// The columns after the name.
pub const SIZE_COLUMN: f32 = 80.0;
pub const CHANGED_COLUMN: f32 = 140.0;
pub const KIND_COLUMN: f32 = 60.0;
pub const COLUMN_GAP: f32 = 18.0;
/// The height of an option with a check box, and of the progress bar.
pub const OPTION: f32 = 24.0;
pub const BAR: f32 = 8.0;
/// What the options of a new archive leave for the list above them, with the buttons around it.
pub const LEAST_LIST: f32 = 256.0;
/// Of a question on top of the window.
pub const QUESTION_WIDTH: f32 = 420.0;

const BODY: f32 = 14.0;
const SMALL: f32 = 12.5;
const HEADING: f32 = 20.0;

// ---------- colours ----------

pub struct Colours {
    /// Behind everything, and behind lists and text fields.
    pub panel: Color32,
    pub surface: Color32,
    /// Thin lines that only separate, and borders of what can be used.
    pub line: Color32,
    pub border: Color32,
    pub text: Color32,
    pub weak: Color32,
    /// The main button of a view, the progress bar and the focus.
    pub accent: Color32,
    pub on_accent: Color32,
    /// Other buttons, also under the mouse.
    pub button: Color32,
    pub button_hovered: Color32,
    /// Behind the selected row.
    pub selected: Color32,
    pub warning: Color32,
}

const fn rgb(value: u32) -> Color32 {
    let [_, r, g, b] = value.to_be_bytes();
    Color32::from_rgb(r, g, b)
}

const LIGHT: Colours = Colours {
    panel: rgb(0xf5f6f6),
    surface: rgb(0xffffff),
    line: rgb(0xd5dadb),
    border: rgb(0x7b878a),
    text: rgb(0x1d2527),
    weak: rgb(0x536064),
    accent: rgb(0x1b5e6b),
    on_accent: rgb(0xffffff),
    button: rgb(0xe6e9ea),
    button_hovered: rgb(0xd9dedf),
    selected: rgb(0xcfe4e8),
    warning: rgb(0x8a4600),
};

const DARK: Colours = Colours {
    panel: rgb(0x1d2224),
    surface: rgb(0x14181a),
    line: rgb(0x384144),
    border: rgb(0x7d898d),
    text: rgb(0xe4e9ea),
    weak: rgb(0xa6b1b4),
    accent: rgb(0x7fc4cf),
    on_accent: rgb(0x0d2126),
    button: rgb(0x313a3d),
    button_hovered: rgb(0x3e494c),
    selected: rgb(0x23454c),
    warning: rgb(0xebb56c),
};

pub fn colours(dark: bool) -> &'static Colours {
    if dark { &DARK } else { &LIGHT }
}

// ---------- everything together ----------

pub fn apply(ctx: &Context) {
    ctx.set_fonts(fonts());
    ctx.set_visuals_of(Theme::Light, visuals(Visuals::light(), &LIGHT));
    ctx.set_visuals_of(Theme::Dark, visuals(Visuals::dark(), &DARK));
    ctx.all_styles_mut(|style| {
        style.text_styles = [
            (TextStyle::Heading, HEADING),
            (TextStyle::Body, BODY),
            (TextStyle::Button, BODY),
            (TextStyle::Monospace, BODY),
            (TextStyle::Small, SMALL),
        ]
        .map(|(name, size)| (name, FontId::new(size, FontFamily::Proportional)))
        .into();
        let spacing = &mut style.spacing;
        spacing.item_spacing = vec2(GAP, GAP);
        spacing.button_padding = vec2(14.0, 6.0);
        spacing.interact_size.y = 30.0;
        spacing.icon_width = 18.0;
        spacing.icon_width_inner = 10.0;
        spacing.icon_spacing = GAP;
        spacing.scroll = egui::style::ScrollStyle::solid();
        style.interaction.selectable_labels = false;
    });
}

/// The font of Windows, which is there and not part of this program, before the ones of egui.
fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let windows = std::env::var_os("SystemRoot").unwrap_or_default();
    let file = std::path::Path::new(&windows).join("Fonts\\segoeui.ttf");
    if cfg!(windows)
        && let Ok(data) = std::fs::read(file)
    {
        let data = Arc::new(FontData::from_owned(data));
        fonts.font_data.insert("system".into(), data);
        let family = fonts.families.entry(FontFamily::Proportional).or_default();
        family.insert(0, "system".into());
    }
    fonts
}

fn visuals(mut visuals: Visuals, colours: &Colours) -> Visuals {
    let round = CornerRadius::same(ROUND);
    visuals.panel_fill = colours.panel;
    visuals.window_fill = colours.panel;
    visuals.window_stroke = Stroke::new(1.0, colours.line);
    visuals.window_corner_radius = CornerRadius::same(ROUND + 3);
    visuals.popup_shadow = Shadow {
        offset: [0, 4],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(60),
    };
    visuals.extreme_bg_color = colours.surface;
    visuals.faint_bg_color = colours.surface;
    visuals.weak_text_color = Some(colours.weak);
    visuals.warn_fg_color = colours.warning;
    visuals.error_fg_color = colours.warning;
    visuals.hyperlink_color = colours.accent;
    visuals.selection.bg_fill = colours.selected;
    visuals.selection.stroke = Stroke::new(1.0, colours.text);
    visuals.indent_has_left_vline = false;
    visuals.text_cursor.stroke.color = colours.accent;

    let widgets = &mut visuals.widgets;
    for (widget, fill, border) in [
        (
            &mut widgets.noninteractive,
            colours.panel,
            Stroke::new(1.0, colours.line),
        ),
        (
            &mut widgets.inactive,
            colours.button,
            Stroke::new(1.0, colours.border),
        ),
        (
            &mut widgets.hovered,
            colours.button_hovered,
            Stroke::new(1.0, colours.border),
        ),
        // pressed, or chosen with the keyboard
        (
            &mut widgets.active,
            colours.button_hovered,
            Stroke::new(2.0, colours.accent),
        ),
        (
            &mut widgets.open,
            colours.button,
            Stroke::new(1.0, colours.border),
        ),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = border;
        widget.fg_stroke = Stroke::new(1.5, colours.text);
        widget.corner_radius = round;
        widget.expansion = 0.0;
    }
    visuals
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As the WCAG defines it.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let light = |c: Color32| {
            let [r, g, b, _] = egui::Rgba::from(c).to_array();
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        light(a).max(light(b)) / light(a).min(light(b))
    }

    #[test]
    fn everything_is_readable() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
        for c in [&LIGHT, &DARK] {
            for (text, behind) in [
                (c.text, c.panel),
                (c.text, c.surface),
                (c.text, c.button),
                (c.text, c.button_hovered),
                (c.text, c.selected),
                (c.weak, c.panel),
                (c.weak, c.surface),
                (c.weak, c.selected),
                (c.warning, c.panel),
                (c.on_accent, c.accent),
            ] {
                assert!(contrast(text, behind) >= 4.5, "{text:?} on {behind:?}");
            }
            for (border, behind) in [(c.border, c.panel), (c.accent, c.panel)] {
                assert!(contrast(border, behind) >= 3.0, "{border:?} on {behind:?}");
            }
        }
    }
}
