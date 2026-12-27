//! Docker (OLARIA-070): "Adicionar › Suporte ao Docker", running and debugging the project in a
//! container with the "Container (Dockerfile)" profile, and the "Contêineres" window.

use std::{collections::HashMap, path::PathBuf};

use gpui_kit::{AppContext as _, Context, Entity, InteractiveElement as _, Stateful, Window};
use olaria_core::{
    docker::{
        Docker, DockerTarget, RunSpec,
        files::{PROFILE, context_of},
        image_name,
    },
    dotnet::msbuild,
};

use super::{
    Workspace, notify_error,
    run::{BuildKind, Program, Starting},
};
use crate::{
    actions::ShowContainers,
    views::editor::{ContainerTab, ContainersEvent, EditorView, OutputSource, TerminalCommand},
};

/// What the container needs, read in the background after the build.
struct Prepared {
    spec: RunSpec,
    dockerfile: PathBuf,
    context: PathBuf,
}

/// Builds the `base` image, replaces an old container and starts the new one. Returns what
/// each command wrote, for the "Ferramentas de Contêiner" output.
fn start_container(
    docker: &Docker,
    prepared: &Prepared,
) -> Result<Vec<String>, (Vec<String>, String)> {
    let mut log = Vec::new();
    let build = prepared.spec.build_arguments(&prepared.dockerfile, &prepared.context);
    let steps: [Vec<String>; 3] = [
        build,
        vec!["rm".into(), "-f".into(), prepared.spec.name.clone()],
        prepared.spec.run_arguments(),
    ];
    for (index, step) in steps.iter().enumerate() {
        log.push(format!("docker {}", step.join(" ")));
        let arguments: Vec<&str> = step.iter().map(String::as_str).collect();
        match docker.capture(&arguments) {
            Ok(output) => log.extend(output.lines().map(str::to_owned)),
            // Removing a container that is not there is fine.
            Err(_) if index == 1 => {}
            Err(error) => return Err((log, error.to_string())),
        }
    }
    Ok(log)
}

impl Workspace {
    /// Replaces `docker`, for the tests.
    pub fn set_docker(&mut self, docker: Docker) {
        self.docker = docker;
    }

    pub(super) fn containers_actions(
        root: Stateful<gpui_kit::Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui_kit::Div> {
        root.on_action(cx.listener(|this, _: &ShowContainers, window, cx| {
            if let Some(editor) = this.editor().cloned() {
                editor.update(cx, |editor, cx| editor.show_containers(window, cx));
                this.refresh_containers(cx);
            }
        }))
    }

    /// The one project to start, when its profile runs in a container.
    pub(super) fn container_item(starting: &[Starting]) -> Option<&Starting> {
        let [item] = starting else { return None };
        let profile = item.profile.as_deref()?;
        msbuild::is_container_profile(&item.project, profile).then_some(item)
    }

    /// "Adicionar › Suporte ao Docker" (and, with `orchestrate`, the compose file too).
    pub(super) fn add_docker_support(
        &mut self,
        editor: &Entity<EditorView>,
        project: PathBuf,
        orchestrate: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let root = editor.read(cx).solution().root.clone();
        let target = DockerTarget {
            context: root,
            is_web: msbuild::project_traits(&project).is_web,
            project,
        };
        let adding = cx.background_spawn(async move {
            let created = target.add_support()?;
            let compose = match orchestrate {
                true => Some(target.add_orchestration()?),
                false => None,
            };
            std::io::Result::Ok((target.dockerfile(), created, compose))
        });
        let editor = editor.clone();
        cx.spawn_in(window, async move |this, cx| {
            let added = adding.await;
            this.update_in(cx, |this, window, cx| match added {
                Ok((dockerfile, created, compose)) => {
                    for file in &created {
                        this.log(
                            OutputSource::Containers,
                            format!("Criado: {}", file.display()),
                            cx,
                        );
                    }
                    if let Some(compose) = &compose {
                        this.log(
                            OutputSource::Containers,
                            format!("Atualizado: {}", compose.display()),
                            cx,
                        );
                    }
                    this.log(
                        OutputSource::Containers,
                        format!("Perfil \"{PROFILE}\" disponível para executar no contêiner."),
                        cx,
                    );
                    this.refresh(cx);
                    let choice = editor.read(cx).run_choice().clone();
                    this.load_run_options(&editor, choice, cx);
                    let shown = compose.unwrap_or(dockerfile);
                    this.open_file(&editor, shown, None, window, cx);
                }
                Err(error) => notify_error(error.to_string(), window, cx),
            })
            .ok();
        })
        .detach();
    }

    /// Builds on this machine, then runs the output on the `base` image of the `Dockerfile`, with
    /// the debugger mounted when `debugs`.
    pub(super) fn start_in_container(
        &mut self,
        item: &Starting,
        debugs: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(debugger) = self.debugger(cx) else { return };
        let Some(editor) = self.editor().cloned() else { return };
        self.stop_program(cx);
        let project = item.project.clone();
        let Some(building) =
            self.build_all(BuildKind::Build, std::slice::from_ref(&project), window, cx)
        else {
            return;
        };
        let (dotnet, docker) = (self.dotnet.clone(), self.docker.clone());
        let config = self.project_config(&project, cx);
        let root = editor.read(cx).solution().root.clone();
        let (profile, name) = (item.profile.clone().unwrap_or_default(), item.name());
        self.run.task = Some(cx.spawn_in(window, async move |this, cx| {
            if !building.await {
                return;
            }
            if debugs && !Self::ensure_debugger(&this, &debugger, cx).await {
                return;
            }
            let tool = debugger.read_with(cx, |debugger, _| debugger.tool().dir().to_path_buf());
            this.update(cx, |this, cx| {
                this.log(
                    OutputSource::Containers,
                    format!("Preparando o contêiner de {name}..."),
                    cx,
                );
                if let Some(editor) = this.editor() {
                    editor.update(cx, |editor, cx| {
                        editor
                            .output()
                            .update(cx, |output, cx| output.show(OutputSource::Containers, cx))
                    });
                }
            })
            .ok();
            let starting = cx.background_spawn({
                let docker = docker.clone();
                async move {
                    let target = msbuild::target_path(&dotnet, &project, &config)
                        .map_err(|error| (Vec::new(), error.to_string()))?;
                    let launch = msbuild::launch_profile(&project, &profile);
                    let mut environment: HashMap<String, String> = launch.environment;
                    environment.remove("ASPNETCORE_URLS");
                    let spec = RunSpec {
                        image: format!("{}:dev", image_name(&project)),
                        name: image_name(&project),
                        output: target.parent().map(PathBuf::from).unwrap_or_default(),
                        program: target
                            .file_name()
                            .unwrap_or_default()
                            .to_string_lossy()
                            .into_owned(),
                        arguments: launch.arguments,
                        environment,
                        debugger: debugs.then_some(tool),
                    };
                    let prepared = Prepared {
                        dockerfile: project.parent().unwrap_or(&project).join("Dockerfile"),
                        context: context_of(&project, &root),
                        spec,
                    };
                    let log = start_container(&docker, &prepared)?;
                    let url =
                        docker.details(&prepared.spec.name).ok().and_then(|it| it.host_url(8080));
                    Ok((prepared.spec, log, url))
                }
            });
            let started = starting.await;
            this.update_in(cx, |this, window, cx| {
                let (spec, log, url) = match started {
                    Ok(started) => started,
                    Err((log, error)) => {
                        for line in log {
                            this.log(OutputSource::Containers, line, cx);
                        }
                        this.log(OutputSource::Containers, format!("Erro: {error}"), cx);
                        return notify_error(
                            format!("Não foi possível iniciar o contêiner: {error}"),
                            window,
                            cx,
                        );
                    }
                };
                for line in log {
                    this.log(OutputSource::Containers, line, cx);
                }
                if let Some(url) = &url {
                    this.log(OutputSource::Containers, format!("{} está em {url}", spec.name), cx);
                }
                this.run.containers.push(spec.name.clone());
                this.run_container_program(&spec, debugs, window, cx);
                this.refresh_containers(cx);
            })
            .ok();
        }));
    }

    /// The tab with what the program writes, and the debugger when `debugs`.
    fn run_container_program(
        &mut self,
        spec: &RunSpec,
        debugs: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(editor) = self.editor().cloned() else { return };
        let command = TerminalCommand {
            title: spec.name.clone().into(),
            folder: spec.output.clone(),
            program: Some((
                self.docker.program().to_string_lossy().into_owned(),
                vec!["logs".into(), "-f".into(), spec.name.clone()],
            )),
            environment: HashMap::new(),
        };
        if debugs {
            editor.update(cx, |editor, cx| editor.set_debugging(true, window, cx));
        }
        let Some(terminal) = self.open_terminal(command, window, cx) else { return };
        let session = match debugs {
            true => {
                let Some(debugger) = self.debugger(cx) else { return };
                let command = self.docker.debugger_command(&spec.name);
                let started = debugger.update(cx, |debugger, cx| {
                    debugger.start_in_container(spec.name.clone(), command, spec.launch_json(), cx)
                });
                let Some(session) = self.check_started(started, window, cx) else { return };
                Some(session)
            }
            false => None,
        };
        self.run.programs.push(Program { terminal, session, detached: None, hot: None });
        self.update_running(cx);
    }

    /// Removes the containers the run started, in the background.
    pub(super) fn remove_containers(&mut self, _: &mut Context<Self>) {
        let names = std::mem::take(&mut self.run.containers);
        if names.is_empty() {
            return;
        }
        let docker = self.docker.clone();
        std::thread::spawn(move || {
            for name in names {
                docker.act("rm", &name).ok();
            }
        });
    }

    /// Reads the list of containers again.
    pub(super) fn refresh_containers(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.editor().and_then(|editor| editor.read(cx).containers_panel())
        else {
            return;
        };
        let docker = self.docker.clone();
        let reading =
            cx.background_spawn(
                async move { docker.containers().map_err(|error| error.to_string()) },
            );
        let panel = panel.downgrade();
        cx.spawn(async move |_, cx| {
            let containers = reading.await;
            panel.update(cx, |panel, cx| panel.set_containers(containers, cx)).ok();
        })
        .detach();
    }

    pub(super) fn on_containers_event(&mut self, event: &ContainersEvent, cx: &mut Context<Self>) {
        let Some(panel) = self.editor().and_then(|editor| editor.read(cx).containers_panel())
        else {
            return;
        };
        let docker = self.docker.clone();
        let panel = panel.downgrade();
        match event.clone() {
            ContainersEvent::Refresh => self.refresh_containers(cx),
            ContainersEvent::Act(verb, id) => {
                let acting = cx.background_spawn(async move { docker.act(verb, &id) });
                cx.spawn(async move |this, cx| {
                    if let Err(error) = acting.await {
                        this.update(cx, |this, cx| {
                            this.log(OutputSource::Containers, format!("Erro: {error}"), cx)
                        })
                        .ok();
                    }
                    this.update(cx, |this, cx| this.refresh_containers(cx)).ok();
                })
                .detach();
            }
            ContainersEvent::Load(id, tab) => {
                let reading = cx.background_spawn(async move {
                    let details = docker.details(&id).unwrap_or_default();
                    let logs = match tab {
                        ContainerTab::Logs => {
                            Some(docker.logs(&id).unwrap_or_else(|error| error.to_string()))
                        }
                        _ => None,
                    };
                    (id, details, logs)
                });
                cx.spawn(async move |_, cx| {
                    let (id, details, logs) = reading.await;
                    panel
                        .update(cx, |panel, cx| {
                            panel.set_details(&id, details, cx);
                            if let Some(logs) = logs {
                                panel.set_logs(&id, logs, cx);
                            }
                        })
                        .ok();
                })
                .detach();
            }
            ContainersEvent::Browse(id, folder) => {
                let reading = cx.background_spawn(async move {
                    let files = docker.files(&id, &folder).map_err(|error| error.to_string());
                    (id, folder, files)
                });
                cx.spawn(async move |_, cx| {
                    let (id, folder, files) = reading.await;
                    panel.update(cx, |panel, cx| panel.set_files(&id, folder, files, cx)).ok();
                })
                .detach();
            }
        }
    }
}
