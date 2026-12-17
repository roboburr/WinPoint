use rust_glass::prelude::*;
use rust_glass::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use rust_glass::winit::window::Window;

struct GlassPreview {
    tint: f32,
    reduced_transparency: bool,
    wallpaper: Option<ImageId>,
}

impl Default for GlassPreview {
    fn default() -> Self {
        Self {
            tint: 0.28,
            reduced_transparency: false,
            wallpaper: None,
        }
    }
}

impl App for GlassPreview {
    fn window_created(&mut self, window: &Window) {
        if matches!(
            window.window_handle().map(|handle| handle.as_raw()),
            Ok(RawWindowHandle::Wayland(_))
        ) {
            eprintln!("WinPoint Glass Preview: using a native Wayland window");
        }
    }

    fn update(&mut self, ctx: &mut Context, _: &FrameInfo) {
        ctx.theme.dark = true;
        ctx.theme.glass_tint = self.tint;
        ctx.theme.reduce_transparency = self.reduced_transparency;

        let image = *self.wallpaper.get_or_insert_with(|| {
            ctx.add_image(WALLPAPER_WIDTH, WALLPAPER_HEIGHT, wallpaper_pixels())
        });
        let screen = ctx.screen;
        let image_aspect = WALLPAPER_WIDTH as f32 / WALLPAPER_HEIGHT as f32;
        let screen_aspect = screen.width() / screen.height().max(1.0);
        let uv_size = if screen_aspect > image_aspect {
            vec2(1.0, image_aspect / screen_aspect)
        } else {
            vec2(screen_aspect / image_aspect, 1.0)
        };
        let uv = Rect::from_center_size(vec2(0.5, 0.5), uv_size);
        ctx.background()
            .image(screen.expand(16.0), 0.0, image, uv, Color::WHITE);

        let panel_width = (screen.width() - 40.0).clamp(240.0, 360.0);
        let center_x = screen.min.x + 24.0 + panel_width / 2.0;
        let panel =
            Rect::from_center_size(vec2(center_x, screen.center().y), vec2(panel_width, 270.0));
        Panel::new("glass-preview", panel)
            .corner(28.0)
            .padding(24.0)
            .show(ctx, |ui| {
                ui.caption("WINPOINT");
                ui.heading("Glasvoorbeeld");
                ui.label(&format!(
                    "Glaskleur · {}%",
                    (self.tint * 100.0).round() as u32
                ));
                let slider = ui.slider(&mut self.tint, 0.0..=1.0);
                ui.ctx.access_label(slider.id, "Glaskleur");
                ui.toggle(&mut self.reduced_transparency, "Minder transparantie");
                if ui.prominent_button("Standaardwaarden herstellen").clicked() {
                    self.tint = Self::default().tint;
                    self.reduced_transparency = false;
                }
            });
    }
}

const WALLPAPER_WIDTH: u32 = 960;
const WALLPAPER_HEIGHT: u32 = 600;

fn wallpaper_pixels() -> Vec<u8> {
    let mut pixels = Vec::with_capacity((WALLPAPER_WIDTH * WALLPAPER_HEIGHT * 4) as usize);
    for y in 0..WALLPAPER_HEIGHT {
        for x in 0..WALLPAPER_WIDTH {
            let x = x as f32 / WALLPAPER_WIDTH as f32;
            let y = y as f32 / WALLPAPER_HEIGHT as f32;
            let wave = y - 0.48 - 0.24 * (x * 4.1 + 0.35).sin();
            let glow = (-9.0 * ((x - 0.73).powi(2) + (y - 0.44).powi(2))).exp();
            let ribbon = (-35.0 * wave.powi(2)).exp();
            let edge = (-195.0 * (wave - 0.065).powi(2)).exp();
            let violet = (-65.0 * (wave + 0.20).powi(2)).exp() * (0.25 + 0.75 * x);
            let grain = ((x * 1714.0).sin() * (y * 1301.0).cos()) * 1.1;
            pixels.extend_from_slice(&[
                (12.0 + 26.0 * glow + 16.0 * ribbon + 32.0 * violet + grain) as u8,
                (17.0 + 30.0 * glow + 66.0 * ribbon + 49.0 * edge + grain) as u8,
                (37.0 + 55.0 * glow + 91.0 * ribbon + 36.0 * violet + grain) as u8,
                255,
            ]);
        }
    }
    pixels
}

fn main() -> Result<(), String> {
    run(
        Options {
            title: "WinPoint · Glasvoorbeeld".into(),
            size: (760.0, 480.0),
            min_size: (380.0, 360.0),
            ..Default::default()
        },
        GlassPreview::default(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_glass::headless::Headless;
    use rust_glass::input::Event;

    fn click(host: &mut Headless, app: &mut GlassPreview, point: Vec2) {
        for event in [
            Event::PointerMoved(point),
            Event::PointerDown,
            Event::PointerUp,
        ] {
            host.step(app, 1.0 / 60.0, &[event]);
        }
        host.step(app, 1.0 / 60.0, &[]);
    }

    fn control(host: &Headless, label: &str) -> Rect {
        host.ctx
            .access_nodes()
            .iter()
            .find(|node| node.focusable && node.label == label)
            .unwrap_or_else(|| panic!("Ontbrekende bediening: {label}"))
            .rect
    }

    #[test]
    #[ignore = "requires a Vulkan device"]
    fn glass_controls_update_and_reset() {
        let mut host = Headless::new(760, 480, 1.0).expect("Vulkan-renderer");
        let mut app = GlassPreview::default();
        host.ctx.set_accessibility(true);
        println!("Grafische backend: {}", host.describe());
        host.step(&mut app, 1.0 / 60.0, &[]);
        let initial_image = host.pixels();

        let slider = control(&host, "Glaskleur");
        let target = vec2(slider.max.x - 26.0, slider.center().y);
        click(&mut host, &mut app, target);
        assert!(app.tint > 0.75);
        assert_eq!(host.ctx.theme.glass_tint, app.tint);
        let tinted_image = host.pixels();
        assert_ne!(initial_image, tinted_image);

        let toggle = control(&host, "Minder transparantie");
        click(&mut host, &mut app, toggle.center());
        assert!(app.reduced_transparency);
        assert!(host.ctx.theme.reduce_transparency);
        assert_ne!(tinted_image, host.pixels());

        let reset = control(&host, "Standaardwaarden herstellen");
        click(&mut host, &mut app, reset.center());
        assert_eq!(app.tint, GlassPreview::default().tint);
        assert!(!app.reduced_transparency);
    }
}
