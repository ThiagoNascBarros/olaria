use std::path::PathBuf;

use gpui_kit::{
    AppContext as _, Bounds, TaskExt as _, WindowBounds, WindowDecorations, WindowOptions,
    component::TitleBar, px, size,
};
use olaria::{assets::Assets, workspace::Workspace};
use olaria_core::{
    config::settings::AppDirs,
    dotnet::Dotnet,
    vcs::git::{SOCKET, ask},
};

fn main() {
    let argument = std::env::args_os().nth(1);
    if argument.as_deref().is_some_and(|argument| argument == "--version") {
        println!("Olaria {}", env!("CARGO_PKG_VERSION"));
        return;
    }
    if let (Some(socket), Some(question)) = (std::env::var_os(SOCKET), &argument) {
        // Git or SSH ran Olaria to ask something: the open window answers.
        match ask(socket.as_ref(), &question.to_string_lossy()) {
            Some(answer) => println!("{answer}"),
            None => std::process::exit(1),
        }
        return;
    }
    let Some(dirs) = AppDirs::from_env() else {
        eprintln!("A Olaria precisa da variável HOME para guardar suas preferências.");
        std::process::exit(1);
    };
    let dotnet = Dotnet::locate(&dirs.home);
    // `olaria <path>` opens the solution, project or folder directly.
    let path = argument.map(PathBuf::from);

    gpui_kit::application().with_assets(Assets).run(move |cx| {
        if let Err(error) = olaria::init(cx) {
            eprintln!("A Olaria não conseguiu iniciar: {error:#}");
            return cx.quit();
        }
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        let bounds = Bounds::centered(None, size(px(1440.), px(900.)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(640.), px(480.))),
            window_decorations: Some(WindowDecorations::Client),
            app_id: Some("olaria".into()),
            ..TitleBar::window_options()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| {
                let mut workspace = Workspace::new(dirs, dotnet, window, cx);
                if let Some(path) = path {
                    workspace.open_solution(path, window, cx);
                }
                workspace
            })
        })
        .detach_and_log_err(cx);
    });
}
