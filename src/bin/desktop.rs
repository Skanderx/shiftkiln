use gpui::{
    App, Bounds, QuitMode, TaskExt, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};
use shiftkiln::{Store, desktop};

fn main() -> anyhow::Result<()> {
    // Finder starts apps with a minimal PATH. Include common package managers
    // without starting a shell or reading shell profiles.
    let mut paths: Vec<_> = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .filter(|p| p.is_absolute())
        .collect();
    if let Some(home) = std::env::var_os("HOME") {
        let home = std::path::PathBuf::from(home);
        paths.extend([home.join(".local/bin"), home.join(".cargo/bin")]);
    }
    paths.extend(["/opt/homebrew/bin".into(), "/usr/local/bin".into()]);
    // SAFETY: this is the single-threaded binary entry point, before GPUI starts.
    unsafe { std::env::set_var("PATH", std::env::join_paths(paths)?) };
    let store = Store::open(None)?;
    gpui_platform::application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(move |cx: &mut App| {
            desktop::init(cx);
            desktop::menus(cx);
            let mut initial = size(px(1072.), px(736.));
            if let Some(display) = cx.primary_display() {
                let space = display.bounds().size;
                initial.width = initial.width.min(space.width - px(36.));
                initial.height = initial.height.min(space.height - px(84.));
            }
            let bounds = Bounds::centered(None, initial, cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    window_min_size: Some(size(px(396.), px(454.))),
                    titlebar: Some(TitlebarOptions {
                        title: Some("Shiftkiln".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
                move |window, cx| desktop::mount(store, true, window, cx),
            )
            .detach_and_log_err(cx);
            cx.activate(true);
        });
    Ok(())
}
