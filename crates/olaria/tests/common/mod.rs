//! Headless Olaria window, with a real disk in a temporary folder.
//!
//! With `OLARIA_SHOTS=folder`, each `shot` saves a PNG drawn by the real renderer.
#![expect(clippy::unwrap_used, reason = "funções auxiliares de teste")]

use std::{
    fs,
    io::ErrorKind,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::Duration,
};

use gpui_kit::{
    Action, AnyWindowHandle, App, AppContext as _, Entity, HeadlessAppContext, MouseButton,
    MouseDownEvent, MouseUpEvent, PlatformInput, Window,
    component::Root,
    px, size,
    test::{TestEventExt as _, TestQueryExt as _, TestWindowExt as _},
};
use olaria::{assets::Assets, workspace::Workspace};
use olaria_core::{
    config::{
        settings::{AppDirs, AutoSave, Settings},
        window_layout::WindowLayout,
    },
    dotnet::Dotnet,
    terminal::SystemTerminal,
};

/// Mimics `dotnet` well enough to create a project, without depending on the SDK.
const FAKE_DOTNET: &str = r#"#!/bin/sh
out=; name=; prev=
for arg; do
  case "$prev" in --output) out=$arg ;; --name) name=$arg ;; esac
  prev=$arg
done
case "$*" in *--dry-run*) echo "File actions would have been taken:"; echo "  Create: ./$name.csproj"
  echo "  Create: ./Program.cs"; exit 0 ;; esac
case "$1 $2" in
  "--version ") v=$(sed -n 's/.*"version": *"\([^"]*\)".*/\1/p' global.json 2>/dev/null | head -n 1)
    case "${v:-10.0.116}" in 8.0.404|10.0.116) echo "${v:-10.0.116}" ;;
      *) echo "SDK $v não encontrado" >&2; exit 145 ;; esac ;;
  "--list-sdks ") printf '8.0.404 [/usr/share/dotnet/sdk]\n10.0.116 [/usr/lib/dotnet/sdk]\n' ;;
  "new sln") echo "<Solution></Solution>" > "$out/$name.slnx"; echo "solução criada" ;;
  "new console") mkdir -p "$out"; echo "<Project Sdk=\"Microsoft.NET.Sdk\"><PropertyGroup><OutputType>Exe</OutputType></PropertyGroup></Project>" > "$out/$name.csproj"
    printf '\357\273\277Console.WriteLine("Hello, World!");\n' > "$out/Program.cs"; echo "projeto criado" ;;
  "sln "*) case "$3" in
      add) sed -i "s#</Solution>#<Project Path=\"$4\" /></Solution>#" "$2"; echo "projeto adicionado" ;;
      remove) sed -i "s#<Project Path=\"$4\" />##" "$2"; echo "projeto removido" ;;
    esac ;;
  restore*) d=$(dirname "$0")
    [ -f "$d/restore-falha" ] && { touch "$d/restore.falhou"; echo "error NU1101: pacote não encontrado" >&2; exit 1; }
    [ -f "$d/restore-401" ] && [ -z "$NuGetPackageSourceCredentials_Empresa" ] && {
      echo "error NU1301: https://pacotes.empresa/v3/index.json 401 (Unauthorized)" >&2; exit 1; }
    echo "restauração concluída" ;;
  "nuget "*) echo "$*" >> "$(dirname "$0")/nuget.log" ;;
  "package search") cat "$(dirname "$0")/search.json" ;;
  "list "*) cat "$(dirname "$0")/audit$4.json" || exit 1 ;;
  build*) echo $$ > "$(dirname "$0")/build.pid"; sleep 300 ;;
  msbuild*) case "$*" in
      *getProperty:LangVersion*) echo '{"Properties":{"LangVersion":"preview","Optimize":"false"}}' ;;
      *) echo "comando inesperado: $*" >&2; exit 1 ;;
    esac ;;
  *) echo "comando inesperado: $*" >&2; exit 1 ;;
esac
"#;

pub struct Ui {
    pub cx: HeadlessAppContext,
    pub window: AnyWindowHandle,
    pub workspace: Entity<Workspace>,
    pub home: PathBuf,
    shots: Option<PathBuf>,
    _dir: tempfile::TempDir,
}

impl Ui {
    pub fn read_editor<R>(
        &mut self,
        read: impl FnOnce(&olaria::views::editor::EditorView, &gpui_kit::App) -> R,
    ) -> R {
        let workspace = self.workspace.clone();
        self.with(|_, cx| read(workspace.read(cx).editor().unwrap().read(cx), cx))
    }

    pub fn read_debugger<R>(
        &mut self,
        read: impl FnOnce(&olaria::integrations::debugger::Debugger) -> R,
    ) -> R {
        self.read_editor(|editor, cx| read(editor.debugger().read(cx)))
    }

    /// Opens Olaria with the fake `dotnet`.
    pub fn new() -> Self {
        Self::with_dotnet(|dir| {
            let path = dir.join("dotnet-falso");
            fs::write(&path, FAKE_DOTNET).unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
            // A parallel test may have forked with this file still open for writing, and until its
            // child switches programs the system refuses to execute it.
            while matches!(
                Command::new(&path).arg("--version").output(),
                Err(error) if error.kind() == ErrorKind::ExecutableFileBusy
            ) {}
            Dotnet::new(path)
        })
    }

    pub fn with_dotnet(dotnet: impl FnOnce(&Path) -> Dotnet) -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("home")).unwrap();
        let dotnet = dotnet(dir.path());
        Self::open(dir, dotnet)
    }

    /// Console project created by the real SDK, with `Program.cs` open.
    pub fn open_console(program: &str) -> (Self, PathBuf) {
        let mut ui = Self::with_dotnet(|_| Dotnet::locate(&std::env::home_dir().unwrap()));
        let folder = ui.home.join("Loja");
        let created = Command::new("dotnet")
            .args(["new", "console", "-n", "Loja", "-o"])
            .arg(&folder)
            .output()
            .unwrap();
        assert!(created.status.success(), "{created:?}");
        fs::write(folder.join("Program.cs"), program).unwrap();
        ui.open_solution(folder.join("Loja.csproj"));
        ui.double_click("Program.cs");
        (ui, folder)
    }

    pub fn open_solution(&mut self, path: PathBuf) {
        let workspace = self.workspace.clone();
        self.with(|window, cx| {
            workspace.update(cx, |workspace, cx| workspace.open_solution(path, window, cx));
        });
        self.settle();
    }

    pub fn act(&mut self, action: impl Action) {
        self.with(|window, cx| window.dispatch_action(Box::new(action), cx));
        self.settle();
    }

    /// Types one letter at a time, like a person.
    pub fn type_text(&mut self, text: &str) {
        for letter in text.chars() {
            self.with(|window, cx| window.input(&letter.to_string(), cx));
        }
    }

    pub fn terminal(&mut self) -> String {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).terminal_text(cx))
    }

    pub fn output(&mut self) -> String {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).output_text(cx))
    }

    pub fn is_building(&mut self) -> bool {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).is_building())
    }

    pub fn errors(&mut self) -> Vec<String> {
        let workspace = self.workspace.clone();
        self.with(|_, cx| workspace.read(cx).problem_codes(cx))
    }

    /// Process of the fake `dotnet build`, which only exits if interrupted.
    pub fn build_process(&self) -> Option<PathBuf> {
        let id = fs::read_to_string(self._dir.path().join("build.pid")).ok()?;
        let process = Path::new("/proc").join(id.trim());
        let is_ours = |line: String| line.contains("dotnet-falso");
        fs::read_to_string(process.join("cmdline")).is_ok_and(is_ours).then_some(process)
    }

    /// Replaces the system terminal with a windowless one that keeps what appeared on screen.
    pub fn fake_system_terminal(&mut self) {
        let path = self._dir.path().join("terminal.sh");
        let script = r#"sleep 60 | script -qfec "$*" "$(dirname "$0")/tela" >/dev/null"#;
        fs::write(&path, script).unwrap();
        let terminal = SystemTerminal::new("/bin/sh", &[path.to_str().unwrap()]);
        let workspace = self.workspace.clone();
        self.with(|_, cx| {
            workspace.update(cx, |workspace, _| workspace.set_system_terminal(terminal));
        });
    }

    pub fn system_terminal(&self) -> String {
        fs::read_to_string(self._dir.path().join("tela")).unwrap_or_default()
    }

    /// Contents of all saved sessions.
    pub fn saved_sessions(&self) -> String {
        let dir = self._dir.path().join("state/sessions");
        let files = fs::read_dir(dir).into_iter().flatten().flatten();
        files.map(|file| fs::read_to_string(file.path()).unwrap_or_default()).collect()
    }

    /// Where the panels are, as saved.
    pub fn window_layout(&self) -> WindowLayout {
        WindowLayout::load(&self._dir.path().join("state/window-layout.json")).unwrap()
    }

    /// Unsaved texts of files that disappeared.
    pub fn recovered_texts(&self) -> Vec<String> {
        let files = fs::read_dir(self._dir.path().join("state/recovered")).into_iter().flatten();
        files.flatten().map(|file| fs::read_to_string(file.path()).unwrap()).collect()
    }

    /// Simulates a crash: abandons the window without closing anything and opens another with the same data.
    pub fn crash_and_reopen(self) -> Self {
        let Self { cx, _dir, .. } = self;
        drop(cx);
        let dotnet = Dotnet::new(_dir.path().join("dotnet-falso"));
        Self::open(_dir, dotnet)
    }

    fn open(dir: tempfile::TempDir, dotnet: Dotnet) -> Self {
        let home = dir.path().join("home");
        let dirs = AppDirs {
            config: dir.path().join("config"),
            state: dir.path().join("state"),
            data: dir.path().join("data"),
            home: home.clone(),
        };
        if !dirs.settings_file().exists() {
            // Most tests need to decide when to save.
            let settings = Settings { auto_save: AutoSave::Off, ..Settings::default() };
            settings.save(&dirs.settings_file()).unwrap();
        }
        let shots = std::env::var_os("OLARIA_SHOTS").map(PathBuf::from);
        let draws = shots.is_some();
        let mut cx = HeadlessAppContext::with_platform(
            Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("Inter")),
            Arc::new(Assets),
            move || match draws {
                true => gpui_kit::platform::current_headless_renderer(),
                false => Ok(None),
            },
        );
        cx.allow_parking();
        cx.update(olaria::init).unwrap();
        let mut workspace = None;
        let window = cx
            .open_window(size(px(1440.), px(900.)), |window, cx| {
                let view = cx.new(|cx| Workspace::new(dirs, dotnet, window, cx));
                workspace = Some(view.clone());
                cx.new(|cx| Root::new(view, window, cx))
            })
            .unwrap();
        let mut ui = Self {
            cx,
            window: window.into(),
            workspace: workspace.unwrap(),
            home,
            shots,
            _dir: dir,
        };
        ui.settle();
        ui
    }

    /// Lets tasks and animations finish and draws the result.
    pub fn settle(&mut self) {
        for _ in 0..4 {
            self.cx.run_until_parked();
            self.cx.advance_clock(Duration::from_millis(250));
            self.cx.run_until_parked();
            self.cx.update_window(self.window, |_, window, cx| window.render_frame(cx)).unwrap();
        }
    }

    /// Waits for something that depends on another process. Fails after one minute.
    pub fn wait_until(&mut self, what: &str, done: impl FnMut(&mut Self) -> bool) {
        self.wait_seconds(60, what, done);
    }

    /// Like [`Ui::wait_until`], for slow work such as a first build on CI.
    pub fn wait_seconds(
        &mut self,
        seconds: u64,
        what: &str,
        mut done: impl FnMut(&mut Self) -> bool,
    ) {
        for _ in 0..seconds * 10 {
            self.cx.run_until_parked();
            self.cx.advance_clock(Duration::from_millis(100));
            self.settle_once();
            if done(self) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        self.shot("falhou");
        panic!("não aconteceu a tempo: {what}");
    }

    fn settle_once(&mut self) {
        self.cx.run_until_parked();
        self.cx.update_window(self.window, |_, window, cx| window.render_frame(cx)).unwrap();
    }

    pub fn with<R>(&mut self, act: impl FnOnce(&mut Window, &mut App) -> R) -> R {
        self.cx.update_window(self.window, |_, window, cx| act(window, cx)).unwrap()
    }

    /// "Criar um projeto" (or "Novo projeto..." already clicked): waits for the templates and goes
    /// to "Configurar seu novo projeto" with the console app chosen.
    pub fn start_new_project(&mut self) {
        if !self.shows("Pesquisar modelos") {
            self.click("Criar um projeto");
        }
        self.wait_until("os modelos aparecerem", |ui| ui.shows("Aplicativo do Console C#"));
        self.click("Próximo");
    }

    /// From "Configurar seu novo projeto": "Próximo", then "Criar" (or "Adicionar").
    pub fn finish_new_project(&mut self) {
        self.click("Próximo");
        let create = if self.shows("Adicionar") { "Adicionar" } else { "Criar" };
        self.click(create);
    }

    /// Clicks the element with this accessible name.
    pub fn click(&mut self, label: &str) {
        self.click_times(label, 1);
    }

    pub fn double_click(&mut self, label: &str) {
        self.click_times(label, 2);
    }

    fn click_times(&mut self, label: &str, times: usize) {
        let position = self.with(|window, _| find(window, label).bounds().center());
        self.click_at(position, times);
    }

    pub fn click_at(&mut self, position: gpui_kit::Point<gpui_kit::Pixels>, times: usize) {
        self.with(|window, cx| {
            let button = MouseButton::Left;
            window.pointer_move(position, None, cx);
            for click_count in 1..=times {
                let down = MouseDownEvent { button, position, click_count, ..Default::default() };
                let up = MouseUpEvent { button, position, click_count, ..Default::default() };
                window.dispatch_event(PlatformInput::MouseDown(down), cx);
                window.dispatch_event(PlatformInput::MouseUp(up), cx);
            }
        });
        self.settle();
    }

    /// Right-clicks the element with this accessible name.
    pub fn right_click(&mut self, label: &str) {
        let position = self.with(|window, _| find(window, label).bounds().center());
        self.right_click_at(position);
    }

    pub fn right_click_at(&mut self, position: gpui_kit::Point<gpui_kit::Pixels>) {
        self.with(|window, cx| {
            let button = MouseButton::Right;
            window.pointer_move(position, None, cx);
            let down = MouseDownEvent { button, position, click_count: 1, ..Default::default() };
            let up = MouseUpEvent { button, position, click_count: 1, ..Default::default() };
            window.dispatch_event(PlatformInput::MouseDown(down), cx);
            window.dispatch_event(PlatformInput::MouseUp(up), cx);
        });
        self.settle();
    }

    /// Rests the pointer on the element with this accessible name, so that its hint shows.
    pub fn hover(&mut self, label: &str) {
        let position = self.with(|window, _| window.find_by_label(label).bounds().center());
        self.with(|window, cx| window.pointer_move(position, None, cx));
        self.settle();
    }

    /// Moves the pointer to the empty editor, so that no tree row is left under it.
    pub fn park_pointer(&mut self) {
        self.with(|window, cx| {
            let position = gpui_kit::point(gpui_kit::px(400.), gpui_kit::px(400.));
            window.pointer_move(position, None, cx);
        });
        self.settle();
    }

    /// Presses keys; a space separates the keys of a chord, like `ctrl-k ctrl-c`.
    pub fn press(&mut self, keys: &str) {
        self.with(|window, cx| keys.split(' ').for_each(|key| window.press(key, cx)));
        self.settle();
    }

    /// Replaces all of the field's text.
    pub fn fill(&mut self, id: &'static str, text: &str) {
        self.with(|window, cx| {
            window.click(id, cx);
            window.press("ctrl-a", cx);
            window.input(text, cx);
        });
        self.settle();
    }

    pub fn shows(&mut self, label: &str) -> bool {
        self.with(|window, _| try_find(window, label).is_some())
    }

    /// As when the user drags the corner of the window.
    pub fn resize(&mut self, width: f32, height: f32) {
        self.with(|window, cx| {
            window.resize(size(px(width), px(height)));
            window.bounds_changed(cx);
        });
        self.settle();
    }

    /// Where the element with this accessible name is.
    pub fn bounds(&mut self, label: &str) -> gpui_kit::Bounds<gpui_kit::Pixels> {
        self.with(|window, _| find(window, label).bounds())
    }

    /// Drags from one point to another, in steps.
    pub fn drag_between(
        &mut self,
        from: gpui_kit::Point<gpui_kit::Pixels>,
        to: gpui_kit::Point<gpui_kit::Pixels>,
    ) {
        self.drag_to(from, to);
        self.with(|window, cx| {
            let button = MouseButton::Left;
            let up = MouseUpEvent { button, position: to, click_count: 1, ..Default::default() };
            window.dispatch_event(PlatformInput::MouseUp(up), cx);
        });
        self.settle();
    }

    /// Like [`Ui::drag_between`], still holding the button at the end.
    pub fn drag_to(
        &mut self,
        from: gpui_kit::Point<gpui_kit::Pixels>,
        to: gpui_kit::Point<gpui_kit::Pixels>,
    ) {
        let button = MouseButton::Left;
        self.with(|window, cx| {
            window.pointer_move(from, None, cx);
            let down =
                MouseDownEvent { button, position: from, click_count: 1, ..Default::default() };
            window.dispatch_event(PlatformInput::MouseDown(down), cx);
        });
        // The first move is short: it is where the drag begins.
        for part in [0.05, 0.4, 0.8, 1.] {
            let position = from + (to - from) * part;
            self.with(|window, cx| window.pointer_move(position, Some(button), cx));
            self.settle_once();
        }
    }

    pub fn right_edge(&mut self, label: &str) -> f32 {
        self.with(|window, _| find(window, label).bounds().right().into())
    }

    pub fn shot(&mut self, name: &str) {
        let Some(dir) = self.shots.clone() else { return };
        // An inactive window hides the editor's selections; a person sees the window in front.
        self.with(|window, _| window.activate_window());
        self.settle();
        self.capture(self.window, name, &dir);
    }

    /// Like [`Ui::shot`], of a window that is not the main one.
    pub fn shot_of(&mut self, window: AnyWindowHandle, name: &str) {
        let Some(dir) = self.shots.clone() else { return };
        self.cx.update_window(window, |_, window, cx| window.render_frame(cx)).unwrap();
        self.capture(window, name, &dir);
    }

    fn capture(&mut self, window: AnyWindowHandle, name: &str, dir: &Path) {
        let image = self.cx.capture_screenshot(window).unwrap();
        fs::create_dir_all(dir).unwrap();
        image.save(dir.join(format!("{name}.png"))).unwrap();
    }
}

/// The element with this accessible name. A document tab has the name of its file, like the item
/// of the Solution Explorer: when both show, the other one is meant (tests reach tabs by role).
fn try_find(window: &Window, label: &str) -> Option<gpui_kit::test::ElementSnapshot> {
    let mut found = window.find_all_by_label(label);
    if found.len() > 1 {
        found.retain(|element| element.role() != Some(gpui_kit::Role::Tab));
    }
    assert!(found.len() <= 1, "rótulo ambíguo {label:?}: {} elementos", found.len());
    found.pop()
}

fn find(window: &Window, label: &str) -> gpui_kit::test::ElementSnapshot {
    try_find(window, label).unwrap_or_else(|| window.find_by_label(label))
}
