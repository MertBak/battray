use std::f32::consts::PI;

use windows_sys::Win32::Foundation::COLORREF;

use super::canvas::PopupCanvas;
use crate::model::DeviceKind;

#[derive(Clone, Copy)]
pub(crate) enum ChromeIcon {
    Refresh,
    Settings,
    Back,
    ChevronDown,
    ChevronUp,
    Close,
    Edit,
    ArrowUp,
    ArrowDown,
    Bolt,
    Info,
    Check,
}

/// Precision anti-aliased vector chrome icons replacing mismatched Unicode glyphs.
pub(crate) fn draw_chrome_icon(
    canvas: &mut PopupCanvas<'_>,
    cx: f32,
    cy: f32,
    scale: f32,
    icon: ChromeIcon,
    color: COLORREF,
) {
    let t = (1.35 * scale).max(1.1);
    let u = scale;
    match icon {
        ChromeIcon::Refresh => {
            // Finish at 315° and follow the tangent into the arrowhead.
            let r = 5.5 * u;
            canvas.draw_arc(cx, cy, r, PI * 0.125, PI * 1.625, t, color);
            let d = r * std::f32::consts::FRAC_1_SQRT_2;
            let (x, y) = (cx + d + 2.0 * u, cy - d + 2.0 * u);
            canvas.draw_line(cx + d, cy - d, x, y, t, color);
            canvas.draw_line(x - 4.0 * u, y, x, y, t, color);
            canvas.draw_line(x, y - 4.0 * u, x, y, t, color);
        }
        ChromeIcon::Settings => {
            // Minimal two-track horizontal sliders (much cleaner than Unicode gear emoji)
            let y1 = cy - 2.9 * u;
            let y2 = cy + 2.9 * u;
            let x0 = cx - 5.5 * u;
            let x1 = cx + 5.5 * u;
            let k1 = cx + 2.0 * u;
            let k2 = cx - 2.0 * u;
            let kr = 1.9 * u;
            canvas.draw_line(x0, y1, k1 - kr, y1, t, color);
            canvas.draw_line(k1 + kr, y1, x1, y1, t, color);
            canvas.stroke_circle(k1, y1, kr, t, color);
            canvas.draw_line(x0, y2, k2 - kr, y2, t, color);
            canvas.draw_line(k2 + kr, y2, x1, y2, t, color);
            canvas.stroke_circle(k2, y2, kr, t, color);
        }
        ChromeIcon::Back => {
            canvas.draw_line(cx + 4.8 * u, cy, cx - 4.6 * u, cy, t, color);
            canvas.draw_line(cx - 4.6 * u, cy, cx - 0.6 * u, cy - 4.0 * u, t, color);
            canvas.draw_line(cx - 4.6 * u, cy, cx - 0.6 * u, cy + 4.0 * u, t, color);
        }
        ChromeIcon::ChevronDown => {
            canvas.draw_line(cx - 3.6 * u, cy - 1.4 * u, cx, cy + 2.0 * u, t, color);
            canvas.draw_line(cx, cy + 2.0 * u, cx + 3.6 * u, cy - 1.4 * u, t, color);
        }
        ChromeIcon::ChevronUp => {
            canvas.draw_line(cx - 3.6 * u, cy + 1.4 * u, cx, cy - 2.0 * u, t, color);
            canvas.draw_line(cx, cy - 2.0 * u, cx + 3.6 * u, cy + 1.4 * u, t, color);
        }
        ChromeIcon::Close => {
            let d = 3.2 * u;
            canvas.draw_line(cx - d, cy - d, cx + d, cy + d, t, color);
            canvas.draw_line(cx + d, cy - d, cx - d, cy + d, t, color);
        }
        ChromeIcon::Edit => {
            // Crisp minimalist diagonal pen
            canvas.draw_line(
                cx - 3.6 * u,
                cy + 3.4 * u,
                cx + 2.6 * u,
                cy - 2.8 * u,
                t,
                color,
            );
            canvas.draw_line(
                cx - 3.6 * u,
                cy + 3.4 * u,
                cx - 1.4 * u,
                cy + 3.4 * u,
                t * 0.9,
                color,
            );
            canvas.draw_line(
                cx + 1.6 * u,
                cy - 3.8 * u,
                cx + 3.6 * u,
                cy - 1.8 * u,
                t,
                color,
            );
        }
        ChromeIcon::ArrowUp => {
            canvas.draw_line(cx, cy + 3.8 * u, cx, cy - 3.6 * u, t, color);
            canvas.draw_line(cx, cy - 3.6 * u, cx - 2.7 * u, cy - 0.9 * u, t, color);
            canvas.draw_line(cx, cy - 3.6 * u, cx + 2.7 * u, cy - 0.9 * u, t, color);
        }
        ChromeIcon::ArrowDown => {
            canvas.draw_line(cx, cy - 3.8 * u, cx, cy + 3.6 * u, t, color);
            canvas.draw_line(cx, cy + 3.6 * u, cx - 2.7 * u, cy + 0.9 * u, t, color);
            canvas.draw_line(cx, cy + 3.6 * u, cx + 2.7 * u, cy + 0.9 * u, t, color);
        }
        ChromeIcon::Bolt => {
            let bt = (1.25 * scale).max(1.0);
            canvas.draw_line(
                cx + 1.0 * u,
                cy - 4.2 * u,
                cx - 1.8 * u,
                cy + 0.3 * u,
                bt,
                color,
            );
            canvas.draw_line(
                cx - 1.8 * u,
                cy + 0.3 * u,
                cx + 1.4 * u,
                cy + 0.3 * u,
                bt,
                color,
            );
            canvas.draw_line(
                cx + 1.4 * u,
                cy + 0.3 * u,
                cx - 1.0 * u,
                cy + 4.2 * u,
                bt,
                color,
            );
        }
        ChromeIcon::Info => {
            canvas.stroke_circle(cx, cy, 5.5 * u, t, color);
            canvas.fill_circle(cx, cy - 2.9 * u, 0.95 * u, color);
            canvas.draw_line(cx, cy - 0.9 * u, cx, cy + 3.8 * u, t, color);
        }
        ChromeIcon::Check => {
            canvas.draw_line(
                cx - 3.8 * u,
                cy + 0.2 * u,
                cx - 1.1 * u,
                cy + 3.0 * u,
                t,
                color,
            );
            canvas.draw_line(
                cx - 1.1 * u,
                cy + 3.0 * u,
                cx + 4.0 * u,
                cy - 3.2 * u,
                t,
                color,
            );
        }
    }
}

/// Precision anti-aliased vector device icons with uniform geometric stroke weight.
pub(super) fn draw_device_icon(
    canvas: &mut PopupCanvas<'_>,
    cx: f32,
    cy: f32,
    scale: f32,
    kind: DeviceKind,
    dev_name: &str,
    color: COLORREF,
) {
    let u = scale;
    let t = (1.5 * u).max(1.2);

    if crate::rustyfiles_sync::is_earbuds_name(dev_name, kind) {
        // Minimalist dual earbud pair
        canvas.stroke_circle(cx - 4.2 * u, cy - 3.0 * u, 2.3 * u, t, color);
        canvas.draw_line(
            cx - 4.2 * u,
            cy - 0.7 * u,
            cx - 3.6 * u,
            cy + 5.6 * u,
            t,
            color,
        );
        canvas.stroke_circle(cx + 4.2 * u, cy - 3.0 * u, 2.3 * u, t, color);
        canvas.draw_line(
            cx + 4.2 * u,
            cy - 0.7 * u,
            cx + 3.6 * u,
            cy + 5.6 * u,
            t,
            color,
        );
        return;
    }

    match kind {
        DeviceKind::Mouse => {
            // Precision wireless mouse outline + scroll wheel
            draw_round_stroke(
                canvas,
                cx - 5.2 * u,
                cy - 7.5 * u,
                cx + 5.2 * u,
                cy + 7.5 * u,
                5.2 * u,
                t,
                color,
            );
            canvas.draw_line(cx, cy - 4.2 * u, cx, cy - 1.4 * u, t, color);
        }
        DeviceKind::Headset => {
            canvas.draw_arc(cx, cy + 0.2 * u, 6.2 * u, PI, PI, t, color);
            draw_round_stroke(
                canvas,
                cx - 7.4 * u,
                cy - 0.4 * u,
                cx - 4.2 * u,
                cy + 5.8 * u,
                1.6 * u,
                t,
                color,
            );
            draw_round_stroke(
                canvas,
                cx + 4.2 * u,
                cy - 0.4 * u,
                cx + 7.4 * u,
                cy + 5.8 * u,
                1.6 * u,
                t,
                color,
            );
        }
        DeviceKind::Gamepad => {
            draw_round_stroke(
                canvas,
                cx - 7.8 * u,
                cy - 4.8 * u,
                cx + 7.8 * u,
                cy + 4.8 * u,
                4.0 * u,
                t,
                color,
            );
            // D-pad
            canvas.draw_line(cx - 4.8 * u, cy, cx - 1.6 * u, cy, t * 0.9, color);
            canvas.draw_line(
                cx - 3.2 * u,
                cy - 1.6 * u,
                cx - 3.2 * u,
                cy + 1.6 * u,
                t * 0.9,
                color,
            );
            // Face buttons
            canvas.fill_circle(cx + 2.4 * u, cy - 1.2 * u, 1.15 * u, color);
            canvas.fill_circle(cx + 4.5 * u, cy + 1.2 * u, 1.15 * u, color);
        }
        DeviceKind::Keyboard => {
            draw_round_stroke(
                canvas,
                cx - 8.0 * u,
                cy - 4.6 * u,
                cx + 8.0 * u,
                cy + 4.6 * u,
                2.0 * u,
                t,
                color,
            );
            // Two minimalist key rows + space bar
            canvas.draw_line(
                cx - 4.8 * u,
                cy - 1.4 * u,
                cx + 4.8 * u,
                cy - 1.4 * u,
                t * 0.85,
                color,
            );
            canvas.draw_line(
                cx - 3.4 * u,
                cy + 1.6 * u,
                cx + 3.4 * u,
                cy + 1.6 * u,
                t * 0.85,
                color,
            );
        }
        DeviceKind::Speaker => {
            draw_round_stroke(
                canvas,
                cx - 5.2 * u,
                cy - 7.2 * u,
                cx + 5.2 * u,
                cy + 7.2 * u,
                2.2 * u,
                t,
                color,
            );
            canvas.stroke_circle(cx, cy + 2.2 * u, 2.6 * u, t * 0.9, color);
            canvas.fill_circle(cx, cy - 3.6 * u, 1.15 * u, color);
        }
        DeviceKind::Phone => {
            draw_round_stroke(
                canvas,
                cx - 4.6 * u,
                cy - 7.4 * u,
                cx + 4.6 * u,
                cy + 7.4 * u,
                2.2 * u,
                t,
                color,
            );
            canvas.draw_line(
                cx - 1.8 * u,
                cy + 4.6 * u,
                cx + 1.8 * u,
                cy + 4.6 * u,
                t * 0.85,
                color,
            );
        }
        DeviceKind::Bluetooth => {
            let pts = [
                (cx - 3.2 * u, cy - 3.2 * u),
                (cx + 3.2 * u, cy + 3.2 * u),
                (cx, cy + 6.8 * u),
                (cx, cy - 6.8 * u),
                (cx + 3.2 * u, cy - 3.2 * u),
                (cx - 3.2 * u, cy + 3.2 * u),
            ];
            canvas.draw_polyline(&pts, t, color);
        }
        DeviceKind::Laptop => {
            draw_round_stroke(
                canvas,
                cx - 6.4 * u,
                cy - 5.0 * u,
                cx + 6.4 * u,
                cy + 2.8 * u,
                1.6 * u,
                t,
                color,
            );
            canvas.draw_line(
                cx - 8.2 * u,
                cy + 5.2 * u,
                cx + 8.2 * u,
                cy + 5.2 * u,
                t,
                color,
            );
        }
        DeviceKind::Ups => {
            draw_round_stroke(
                canvas,
                cx - 5.2 * u,
                cy - 6.8 * u,
                cx + 5.2 * u,
                cy + 6.8 * u,
                2.0 * u,
                t,
                color,
            );
            draw_chrome_icon(canvas, cx, cy, u * 0.82, ChromeIcon::Bolt, color);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_round_stroke(
    canvas: &mut PopupCanvas<'_>,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    r: f32,
    t: f32,
    color: COLORREF,
) {
    let rad = r.min((x1 - x0) * 0.5).min((y1 - y0) * 0.5);
    // Four straight sides
    canvas.draw_line(x0 + rad, y0, x1 - rad, y0, t, color);
    canvas.draw_line(x1, y0 + rad, x1, y1 - rad, t, color);
    canvas.draw_line(x1 - rad, y1, x0 + rad, y1, t, color);
    canvas.draw_line(x0, y1 - rad, x0, y0 + rad, t, color);
    // Four corner arcs
    if rad > 0.4 {
        let q = PI * 0.5;
        canvas.draw_arc(x0 + rad, y0 + rad, rad, PI, q, t, color);
        canvas.draw_arc(x1 - rad, y0 + rad, rad, -q, q, t, color);
        canvas.draw_arc(x1 - rad, y1 - rad, rad, 0.0, q, t, color);
        canvas.draw_arc(x0 + rad, y1 - rad, rad, q, q, t, color);
    }
}
