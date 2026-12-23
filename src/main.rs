#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod git;
mod ipc;
mod shell_menu;
mod state;
mod theme;
mod ui;

use eframe::egui;
use std::sync::Arc;
use ui::LwGitApp;

fn configure_windows_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();

    // Load a Windows CJK font so Chinese commit messages & filenames render crisply.
    let cjk_candidates = [
        r"C:\Windows\Fonts\msyh.ttc",
        r"C:\Windows\Fonts\msyh.ttf",
        r"C:\Windows\Fonts\simhei.ttf",
        r"C:\Windows\Fonts\seguisym.ttf",
    ];
    for path in cjk_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("win_cjk".to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
            if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Proportional) {
                fam.insert(0, "win_cjk".to_owned());
            }
            if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
                fam.push("win_cjk".to_owned());
            }
            break;
        }
    }

    // Prefer JetBrains Mono / Cascadia Mono / Consolas for code & diffs.
    let mono_candidates = [
        r"C:\Windows\Fonts\JetBrainsMono-Regular.ttf",
        r"C:\Windows\Fonts\CascadiaMono.ttf",
        r"C:\Windows\Fonts\consola.ttf",
    ];
    for path in mono_candidates {
        if let Ok(bytes) = std::fs::read(path) {
            fonts
                .font_data
                .insert("win_mono".to_owned(), Arc::new(egui::FontData::from_owned(bytes)));
            if let Some(fam) = fonts.families.get_mut(&egui::FontFamily::Monospace) {
                fam.insert(0, "win_mono".to_owned());
            }
            break;
        }
    }

    ctx.set_fonts(fonts);
}

fn build_app_icon() -> egui::IconData {
    const SIZE: usize = 64;
    let mut rgba = vec![0u8; SIZE * SIZE * 4];

    let set_px = |buf: &mut [u8], x: i32, y: i32, col: [u8; 4]| {
        if x < 0 || y < 0 || x >= SIZE as i32 || y >= SIZE as i32 {
            return;
        }
        let idx = ((y as usize) * SIZE + (x as usize)) * 4;
        let a = col[3] as f32 / 255.0;
        let inv = 1.0 - a;
        buf[idx] = (col[0] as f32 * a + buf[idx] as f32 * inv) as u8;
        buf[idx + 1] = (col[1] as f32 * a + buf[idx + 1] as f32 * inv) as u8;
        buf[idx + 2] = (col[2] as f32 * a + buf[idx + 2] as f32 * inv) as u8;
        buf[idx + 3] = (col[3] as f32 + buf[idx + 3] as f32 * inv).min(255.0) as u8;
    };

    // Rounded dark background card with JetBrains Blue border
    let r = 12.0_f32;
    let pad = 4.0_f32;
    for y in 0..SIZE {
        for x in 0..SIZE {
            let fx = x as f32 + 0.5;
            let fy = y as f32 + 0.5;
            let cx = fx.clamp(pad + r, SIZE as f32 - pad - r);
            let cy = fy.clamp(pad + r, SIZE as f32 - pad - r);
            let dist = ((fx - cx).powi(2) + (fy - cy).powi(2)).sqrt() - r;
            if dist <= 0.5 {
                let edge_alpha = ((0.5 - dist).clamp(0.0, 1.0) * 255.0) as u8;
                let col = if dist > -2.5 {
                    [53, 116, 240, edge_alpha] // #3574F0 border
                } else {
                    [30, 35, 46, edge_alpha] // #1E232E fill
                };
                set_px(&mut rgba, x as i32, y as i32, col);
            }
        }
    }

    let draw_disk = |buf: &mut [u8], cx: f32, cy: f32, rad: f32, col: [u8; 3]| {
        let min_x = (cx - rad - 1.5).floor() as i32;
        let max_x = (cx + rad + 1.5).ceil() as i32;
        let min_y = (cy - rad - 1.5).floor() as i32;
        let max_y = (cy + rad + 1.5).ceil() as i32;
        for y in min_y..=max_y {
            for x in min_x..=max_x {
                let d = ((x as f32 + 0.5 - cx).powi(2) + (y as f32 + 0.5 - cy).powi(2)).sqrt();
                let a = (rad + 0.6 - d).clamp(0.0, 1.0);
                if a > 0.0 {
                    set_px(buf, x, y, [col[0], col[1], col[2], (a * 255.0) as u8]);
                }
            }
        }
    };

    // Vertical main trunk (blue)
    for t in 0..=40 {
        let y = 18.0 + (t as f32 / 40.0) * 28.0;
        draw_disk(&mut rgba, 22.0, y, 2.3, [84, 157, 245]);
    }
    // Curved branch lane (green) from (22, 38) to (42, 22)
    for t in 0..=48 {
        let u = t as f32 / 48.0;
        let inv = 1.0 - u;
        let x = inv.powi(3) * 22.0 + 3.0 * inv.powi(2) * u * 22.0 + 3.0 * inv * u.powi(2) * 42.0 + u.powi(3) * 42.0;
        let y = inv.powi(3) * 38.0 + 3.0 * inv.powi(2) * u * 29.0 + 3.0 * inv * u.powi(2) * 31.0 + u.powi(3) * 22.0;
        draw_disk(&mut rgba, x, y, 2.3, [106, 189, 114]);
    }

    // 3 Commit nodes with crisp white rings
    for &(cx, cy, col) in &[
        (22.0, 18.0, [53, 116, 240]),
        (22.0, 46.0, [232, 179, 57]),
        (42.0, 22.0, [106, 189, 114]),
    ] {
        draw_disk(&mut rgba, cx, cy, 6.2, [255, 255, 255]);
        draw_disk(&mut rgba, cx, cy, 4.4, col);
    }

    egui::IconData {
        rgba,
        width: SIZE as u32,
        height: SIZE as u32,
    }
}

fn main() -> eframe::Result<()> {
    let mut new_window = false;
    let mut initial_repos: Vec<String> = Vec::new();

    for arg in std::env::args().skip(1) {
        match arg.as_str() {
            "--register-context-menu" => {
                if let Err(e) = shell_menu::register() {
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
                return Ok(());
            }
            "--unregister-context-menu" => {
                if let Err(e) = shell_menu::unregister() {
                    eprintln!("Error: {e}");
                    std::process::exit(1);
                }
                return Ok(());
            }
            "--new-window" => {
                new_window = true;
            }
            _ => {
                initial_repos.push(arg);
            }
        }
    }

    // Forward to an already-running LWGit window so Explorer right-clicks open as new tabs.
    if !new_window {
        if initial_repos.is_empty() {
            if ipc::try_forward_to_running_instance(None) {
                return Ok(());
            }
        } else if ipc::try_forward_to_running_instance(Some(&initial_repos[0])) {
            for extra in initial_repos.iter().skip(1) {
                let _ = ipc::try_forward_to_running_instance(Some(extra));
            }
            return Ok(());
        }
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("LWGit")
            .with_icon(Arc::new(build_app_icon()))
            .with_inner_size([1440.0, 900.0])
            .with_min_inner_size([960.0, 600.0]),
        ..Default::default()
    };

    eframe::run_native(
        "LWGit",
        options,
        Box::new(move |cc| {
            configure_windows_fonts(&cc.egui_ctx);
            let ipc_rx = if new_window {
                None
            } else {
                Some(ipc::start_ipc_server(cc.egui_ctx.clone()))
            };
            Ok(Box::new(LwGitApp::new(initial_repos, ipc_rx)))
        }),
    )
}
