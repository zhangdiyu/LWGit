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
