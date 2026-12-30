//! Gain uses a fixed scale on cards and a shared, possibly wider scale in history.
use gtk::{cairo, gdk};

pub(crate) const MAX_GAIN: f64 = 1.5;

pub(crate) fn draw_color(cr: &cairo::Context, color: gdk::RGBA, alpha: Option<f64>) {
    cr.set_source_rgba(
        color.red().into(),
        color.green().into(),
        color.blue().into(),
        alpha.unwrap_or(color.alpha().into()),
    );
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_gain(
    cr: &cairo::Context,
    width: i32,
    height: i32,
    gain: Option<f64>,
    accent: gdk::RGBA,
    extra: gdk::RGBA,
    ink: gdk::RGBA,
    track: Option<gdk::RGBA>,
    maximum: f64,
) {
    let _ = paint(cr, width, height, gain, accent, extra, ink, track, maximum);
}

#[allow(clippy::too_many_arguments)]
fn paint(
    cr: &cairo::Context,
    width: i32,
    height: i32,
    gain: Option<f64>,
    accent: gdk::RGBA,
    extra: gdk::RGBA,
    ink: gdk::RGBA,
    track: Option<gdk::RGBA>,
    maximum: f64,
) -> Result<(), cairo::Error> {
    let w = f64::from(width);
    let y = f64::from(height / 2);
    let unity = (w / maximum).round();
    let thickness = if track.is_some() { 8.0 } else { 7.0 };
    let top = y - thickness / 2.0;
    let bar = |end: f64| {
        if track.is_some() {
            cr.rectangle(0.0, top, end, thickness);
            cr.fill()
        } else {
            let radius = end.min(thickness) / 2.0;
            cr.set_line_width(2.0 * radius);
            cr.set_line_cap(cairo::LineCap::Round);
            cr.move_to(radius, y);
            cr.line_to(end - radius, y);
            cr.stroke()
        }
    };
    if let Some(background) = track {
        // Keep thirds exact, including when the allocated width is not divisible by three.
        let count = (width / 9).clamp(1, 10) * 3;
        cr.save()?;
        let mut start = 0.0;
        for index in 1..=count {
            let end = (f64::from(index) * w / f64::from(count)).round();
            cr.rectangle(start, top, end - start - 1.0, thickness);
            start = end;
        }
        cr.clip();
        draw_color(cr, background, None);
    } else {
        draw_color(cr, ink, Some(0.16));
    }
    bar(w)?;
    if let Some(value) = gain.filter(|v| *v > 0.0) {
        let end = w * (value / maximum).min(1.0);
        draw_color(cr, accent, None);
        bar(end)?;
        if end > unity {
            cr.save()?;
            cr.rectangle(unity, top, end - unity, thickness);
            cr.clip();
            draw_color(cr, extra, None);
            bar(end)?;
            cr.restore()?;
        }
    }
    if track.is_some() {
        cr.restore()?;
    }
    match gain {
        None => {
            cr.save()?;
            cr.rectangle(0.0, y - 3.0, w, 6.0);
            cr.clip();
            draw_color(cr, ink, Some(0.45));
            cr.set_line_width(1.5);
            for x in (0..width).step_by(8) {
                cr.move_to(f64::from(x) - 3.0, y + 3.0);
                cr.line_to(f64::from(x) + 3.0, y - 3.0);
            }
            cr.stroke()?;
            cr.restore()?;
        }
        Some(0.0) => {
            draw_color(cr, accent, None);
            cr.rectangle(0.0, y - 4.5, 3.0, 9.0);
            cr.fill()?;
        }
        Some(value) if value > maximum => {
            draw_color(cr, extra, None);
            cr.move_to(w - 5.0, y - 7.0);
            cr.line_to(w, y);
            cr.line_to(w - 5.0, y + 7.0);
            cr.fill()?;
        }
        _ => {}
    }
    draw_color(cr, ink, None);
    let half = if track.is_some() { 10.0 } else { 7.0 };
    cr.rectangle(unity - 1.0, y - half, 2.0, 2.0 * half);
    cr.fill()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gauge_scale_and_markers() {
        let pixel = |gain: Option<f64>, scale, segmented: bool, x: usize, y: usize| {
            let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, 150, 24).unwrap();
            let cr = cairo::Context::new(&surface).unwrap();
            draw_gain(
                &cr,
                150,
                24,
                gain,
                gdk::RGBA::RED,
                gdk::RGBA::BLUE,
                gdk::RGBA::BLACK,
                segmented.then_some(gdk::RGBA::WHITE),
                scale,
            );
            drop(cr);
            let i = (150 * y + x) * 4;
            let data = surface.data().unwrap();
            u32::from_ne_bytes(data[i..i + 4].try_into().unwrap())
        };
        assert_eq!(pixel(Some(0.0), MAX_GAIN, false, 1, 12), 0xffff0000);
        assert_ne!(pixel(None, MAX_GAIN, false, 1, 12), 0xffff0000);
        assert_eq!(pixel(Some(1.4), MAX_GAIN, false, 100, 6), 0xff000000);
        assert_eq!(pixel(Some(1.4), MAX_GAIN, false, 115, 12), 0xff0000ff);
        assert_eq!(pixel(Some(2.0), 3.0, false, 50, 6), 0xff000000);
        assert_eq!(pixel(Some(2.0), MAX_GAIN, false, 145, 7), 0xff0000ff);
        assert_eq!(pixel(Some(1.5), MAX_GAIN, false, 145, 7), 0);
        assert_eq!(pixel(Some(1.0), MAX_GAIN, true, 9, 12), 0);
        assert_eq!(pixel(Some(1.0), MAX_GAIN, false, 9, 12), 0xffff0000);
    }
}
