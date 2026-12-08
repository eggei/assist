mod actions;
mod agent;
mod app;
mod avatars;
mod babysit;
mod check;
mod cleanup;
mod config;
mod diff;
mod feedback;
mod find;
mod images;
mod instance;
mod logging;
mod main_window;
mod model;
mod notch;
mod permissions;
mod process;
mod prompts;
mod shell_path;
mod shortcuts;
mod source;
mod store;
mod stream;
mod sync;
mod ui;
mod usage;

use gpui_kit::component::Theme;
use gpui_kit::*;

actions!(assist, [Quit]);

fn main() {
    let path_note = shell_path::adopt();
    logging::init();
    if let Some(note) = path_note {
        log::info!("{note}");
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--check") {
        if let Err(e) = check::run(&args[1..]) {
            eprintln!("error: {e:#}");
            std::process::exit(1);
        }
        return;
    }
    if let Err(e) = instance::acquire() {
        logging::fatal(&format!("{e:#}"));
    }
    log::info!("assist {} starting", env!("CARGO_PKG_VERSION"));
    gpui_kit::application().with_assets(gpui_kit::assets::Assets).run(|cx| {
        gpui_kit::init(cx);
        Theme::sync_system_appearance(None, cx);
        cx.bind_keys([KeyBinding::new("cmd-q", Quit, None)]);
        cx.bind_keys(app::find_key_bindings());
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_app_quit(|_| async { process::kill_all() }).detach();

        let bounds = config::Config::load()
            .ok()
            .and_then(|c| c.window)
            .map(|f| Bounds::new(point(px(f.x), px(f.y)), size(px(f.width), px(f.height))))
            .filter(|b| on_screen(b, cx))
            .unwrap_or_else(|| Bounds::centered(None, size(px(1480.), px(920.)), cx));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..gpui_kit::component::TitleBar::window_options()
        };
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some("assist".into()),
                ..gpui_kit::component::TitleBar::title_bar_options()
            }),
            ..options
        };
        let (main_window, workspace) =
            gpui_kit::open_window(options, cx, |window, cx| cx.new(|cx| app::Workspace::new(window, cx)))
                .expect("failed to open window");
        // The notch indicator is a window too: only closing the main one quits. On macOS
        // closing it hides assist instead (see `main_window`).
        let main_id = main_window.window_id();
        cx.on_window_closed(move |cx, id| {
            if id == main_id {
                cx.quit();
            }
        })
        .detach();
        main_window::keep_running_when_closed(main_window, cx);
        notch::open(workspace, main_window, cx);
        cx.activate(true);
    });
}

/// A saved window frame is used only if it is a usable size and most of its title bar is on
/// a display that's still connected.
fn on_screen(b: &Bounds<Pixels>, cx: &App) -> bool {
    if b.size.width < px(640.) || b.size.height < px(400.) {
        return false;
    }
    let title_bar = Bounds::new(b.origin, size(b.size.width, px(30.)));
    cx.displays().iter().any(|d| {
        let shown = d.bounds().intersect(&title_bar);
        shown.size.width >= px(100.) && shown.size.height > px(0.)
    })
}
