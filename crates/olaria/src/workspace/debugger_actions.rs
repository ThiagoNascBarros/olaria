//! The commands of the menu "Depurar".

use gpui_kit::{Context, InteractiveElement as _, Stateful};

use super::Workspace;
use crate::{actions::*, integrations::debugger::Trip};

impl Workspace {
    pub(super) fn debugger_actions(
        root: Stateful<gpui_kit::Div>,
        cx: &mut Context<Self>,
    ) -> Stateful<gpui_kit::Div> {
        root.on_action(
            cx.listener(|this, _: &Run, window, cx| this.start_program(false, window, cx)),
        )
        .on_action(cx.listener(|this, _: &Stop, _, cx| this.stop_program(cx)))
        .on_action(cx.listener(|this, _: &Debug, window, cx| {
            if let Some(debugger) = this.debugger(cx) {
                debugger.update(cx, |debugger, _| debugger.clear_destination());
            }
            this.debug(window, cx);
        }))
        .on_action(cx.listener(|this, _: &Watch, window, cx| {
            this.hot_reload(window, cx);
        }))
        .on_action(cx.listener(|this, _: &RestartHotReload, _, cx| {
            this.restart_hot_reload(cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleApplyOnSave, window, cx| {
            this.toggle_debugger_option(|it| &mut it.apply_on_save, false, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleHotReload, window, cx| {
            this.toggle_debugger_option(|it| &mut it.hot_reload, true, window, cx);
        }))
        .on_action(cx.listener(|this, _: &Pause, _, cx| this.pause(cx)))
        .on_action(cx.listener(|this, _: &ToggleBreakpointEnabled, window, cx| {
            this.change_breakpoint_here(BreakpointCommand::Enable, window, cx);
        }))
        .on_action(cx.listener(|this, action: &ChangeBreakpoint, window, cx| {
            this.change_breakpoint(action.line, action.command, window, cx);
        }))
        .on_action(cx.listener(|this, _: &NewFunctionBreakpoint, window, cx| {
            this.new_function_breakpoint(window, cx);
        }))
        .on_action(cx.listener(|this, _: &DeleteAllBreakpoints, _, cx| {
            this.delete_all_breakpoints(cx);
        }))
        .on_action(cx.listener(|this, _: &AttachToProcess, window, cx| {
            this.show_attach(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ReattachToProcess, window, cx| {
            this.reattach(window, cx);
        }))
        .on_action(cx.listener(|this, _: &DetachAll, _, cx| this.detach_all(cx)))
        .on_action(cx.listener(|this, _: &StopProcess, _, cx| {
            this.stop_current(cx);
        }))
        .on_action(cx.listener(|this, _: &StepOver, _, cx| this.step("next", cx)))
        .on_action(cx.listener(|this, _: &StepInto, _, cx| this.step("stepIn", cx)))
        .on_action(cx.listener(|this, _: &StepOut, _, cx| this.step("stepOut", cx)))
        .on_action(cx.listener(|this, _: &ToggleBreakpoint, _, cx| {
            this.toggle_breakpoint(cx);
        }))
        .on_action(cx.listener(|this, _: &EditCondition, window, cx| {
            this.change_breakpoint_here(BreakpointCommand::Settings, window, cx);
        }))
        .on_action(cx.listener(|this, _: &QuickWatch, window, cx| {
            this.quick_watch(window, cx);
        }))
        .on_action(cx.listener(|this, _: &ShowParallelStacks, window, cx| {
            if let Some(editor) = this.editor().cloned() {
                editor.update(cx, |editor, cx| editor.show_parallel_stacks(window, cx));
            }
        }))
        .on_action(cx.listener(|this, window_of: &ShowDebugWindow, window, cx| {
            if let Some(editor) = this.editor().cloned() {
                let kind = window_of.0;
                editor.update(cx, |editor, cx| editor.show_debug_panel(kind, window, cx));
            }
        }))
        .on_action(cx.listener(|this, _: &RunToCursor, window, cx| {
            this.run_to_cursor(Trip::Run, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ForceRunToCursor, window, cx| {
            this.run_to_cursor(Trip::Force, window, cx);
        }))
        .on_action(cx.listener(|this, action: &RunToLine, window, cx| {
            this.run_to_line(action.0, Trip::Run, window, cx);
        }))
        .on_action(cx.listener(|this, action: &StepIntoCall, window, cx| {
            this.step_into_call(action.0, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleJustMyCode, window, cx| {
            this.toggle_debugger_option(|it| &mut it.just_my_code, true, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleStepOverProperties, window, cx| {
            this.toggle_debugger_option(|it| &mut it.skip_properties, true, window, cx);
        }))
        .on_action(cx.listener(|this, _: &ToggleExternalCode, window, cx| {
            this.toggle_debugger_option(|it| &mut it.show_external_code, false, window, cx);
        }))
    }
}
