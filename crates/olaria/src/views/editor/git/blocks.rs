//! The commands of each block of a change in the diff tab (OLARIA-058), and of the lines selected
//! by their numbers.

use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement as _, ParentElement as _,
    Styled as _,
    component::{
        ActiveTheme as _, Icon, Sizable as _,
        button::{Button, ButtonVariants as _},
        diff::{Diff, DiffAnnotation, DiffLinePosition, DiffLineRange, DiffMode, DiffSide},
        h_flex,
    },
    div,
};
use olaria_core::vcs::git::{Block, Change, ChangeKind, LineAction, Lines};

use super::{DiffPanel, DiffSource, GitEvent};
use crate::assets::AppIcon;

/// The changed lines of the blocks that a selection covers.
fn selected_lines(blocks: &[Block], range: &DiffLineRange, mode: DiffMode) -> Lines {
    let mut lines = Lines::default();
    let (start, end) = (range.start().min(range.end()), range.start().max(range.end()));
    if range.side() == range.end_side() {
        let chosen = |side: &std::ops::Range<usize>| {
            side.clone().filter(|line| (start..=end).contains(line)).collect::<Vec<_>>()
        };
        for block in blocks {
            let (mine, other) = match range.side() {
                DiffSide::Original => (&block.old, &block.new),
                DiffSide::Modified => (&block.new, &block.old),
            };
            let mine_lines = chosen(mine);
            // Side by side, a line goes with the one it is next to: it takes its place.
            let pairs: Vec<usize> = match mode {
                DiffMode::Split => mine_lines
                    .iter()
                    .map(|line| other.start + line - mine.start)
                    .filter(|line| other.contains(line))
                    .collect(),
                _ => Vec::new(),
            };
            let (old, new) = match range.side() {
                DiffSide::Original => (mine_lines, pairs),
                DiffSide::Modified => (pairs, mine_lines),
            };
            lines.old.extend(old);
            lines.new.extend(new);
        }
        return lines;
    }
    // From one side to the other, in one column: what is between them in the order of the patch,
    // where each block has the lines that left before the ones that came.
    let place = |side: DiffSide, line: usize| {
        let mut shift = 0isize;
        for block in blocks {
            let limit = if side == DiffSide::Original { block.old.start } else { block.new.start };
            if line < limit {
                break;
            }
            match side {
                DiffSide::Original if block.old.contains(&line) => {
                    return (block.new.start, 0, line);
                }
                DiffSide::Modified if block.new.contains(&line) => {
                    return (block.new.start, 1, line);
                }
                _ => shift = block.new.end as isize - block.old.end as isize,
            }
        }
        let line = match side {
            DiffSide::Original => line.saturating_add_signed(shift),
            DiffSide::Modified => line,
        };
        (line, 0, 0)
    };
    let mut ends = [place(range.side(), range.start()), place(range.end_side(), range.end())];
    ends.sort_unstable();
    let is_inside = |place| ends[0] <= place && place <= ends[1];
    for block in blocks {
        let start = block.new.start;
        lines.old.extend(block.old.clone().filter(|line| is_inside((start, 0, *line))));
        lines.new.extend(block.new.clone().filter(|line| is_inside((start, 1, *line))));
    }
    lines
}

impl DiffPanel {
    /// The change on screen, when its lines can be staged or taken back.
    fn editable_change(&self) -> Option<(&Change, bool)> {
        match &self.source {
            DiffSource::Change(change, staged)
                if change.kind != ChangeKind::Conflicted && self.notice.is_none() =>
            {
                Some((change, *staged))
            }
            _ => None,
        }
    }

    /// Selects lines, as a drag over their numbers does.
    pub fn select_lines(&mut self, range: DiffLineRange, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| state.set_selected_lines(Some(range), cx));
        cx.notify();
    }

    fn apply(&mut self, action: LineAction, lines: Lines, cx: &mut Context<Self>) {
        self.discarding = None;
        if let Some((change, _)) = self.editable_change() {
            cx.emit(GitEvent::ApplyLines {
                change: change.clone(),
                action,
                shown: self.patch.clone(),
                lines,
            });
        }
        self.state.update(cx, |state, cx| state.set_selected_lines(None, cx));
        cx.notify();
    }

    /// "Preparar 2 linhas", while there are lines selected.
    pub(super) fn render_selection(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (_, staged) = self.editable_change()?;
        let state = self.state.read(cx);
        let range = state.selected_lines()?;
        let lines = selected_lines(&self.blocks, &range, state.mode());
        let count = match range.side() == range.end_side() {
            true if range.side() == DiffSide::Original => lines.old.len(),
            true => lines.new.len(),
            false => lines.old.len() + lines.new.len(),
        };
        if count == 0 {
            return None;
        }
        let (verb, action, icon) = match staged {
            true => ("Retirar", LineAction::Unstage, AppIcon::Subtract),
            false => ("Preparar", LineAction::Stage, AppIcon::Add),
        };
        let label = match count {
            1 => format!("{verb} 1 linha"),
            count => format!("{verb} {count} linhas"),
        };
        let button = Button::new("selected-lines")
            .primary()
            .small()
            .icon(Icon::new(icon))
            .label(label)
            .accessibility_label(format!("{verb} linhas selecionadas"))
            .on_click(cx.listener(move |this, _, _, cx| this.apply(action, lines.clone(), cx)));
        Some(button.into_any_element())
    }

    /// The diff with a row of commands above each block.
    pub(super) fn render_diff(&self, cx: &mut Context<Self>) -> Diff {
        let diff = Diff::new(&self.state);
        let Some((_, staged)) = self.editable_change() else { return diff };
        let path = self.state.read(cx).files().first().map(|file| file.path().clone());
        let Some(path) = path else { return diff };
        let annotations = self.blocks.iter().enumerate().map(|(index, block)| {
            // Below the line before the block, so above it.
            match block.new.start {
                0 | 1 => DiffAnnotation::file(("block", index), path.clone()),
                line => {
                    let place = DiffLinePosition::new(path.clone(), DiffSide::Modified, line - 1);
                    DiffAnnotation::line(("block", index), place)
                }
            }
        });
        let this = cx.weak_entity();
        let discarding = self.discarding;
        diff.annotations(annotations.collect::<Vec<_>>()).render_annotation(
            move |annotation, _, cx| {
                let gpui_kit::ElementId::NamedInteger(_, index) = annotation.id() else {
                    return div();
                };
                let index = *index as usize;
                let button = |id: &'static str, label: &'static str, icon| {
                    Button::new((id, index))
                        .ghost()
                        .xsmall()
                        .icon(Icon::new(icon))
                        .label(label)
                        .accessibility_label(format!("{label} {}", index + 1))
                };
                let apply = |action| {
                    let this = this.clone();
                    move |_: &gpui_kit::ClickEvent,
                          _: &mut gpui_kit::Window,
                          cx: &mut gpui_kit::App| {
                        this.update(cx, |this, cx| {
                            if let Some(block) = this.blocks.get(index) {
                                this.apply(action, Lines::from(block), cx);
                            }
                        })
                        .ok();
                    }
                };
                let ask = |wanted: Option<usize>| {
                    let this = this.clone();
                    move |_: &gpui_kit::ClickEvent,
                          _: &mut gpui_kit::Window,
                          cx: &mut gpui_kit::App| {
                        this.update(cx, |this, cx| {
                            this.discarding = wanted;
                            cx.notify();
                        })
                        .ok();
                    }
                };
                let muted = cx.theme().muted_foreground;
                let title =
                    div().text_xs().text_color(muted).child(format!("Trecho {}", index + 1));
                // The kit leaves more room than a row of small buttons needs.
                let row = h_flex().id(("block-row", index)).my(gpui_kit::px(-8.)).gap_1();
                let row = row.child(title);
                let row = match (staged, discarding == Some(index)) {
                    (true, _) => row.child(
                        button("unstage-block", "Retirar trecho", AppIcon::Subtract)
                            .on_click(apply(LineAction::Unstage)),
                    ),
                    (false, true) => row
                        .child(div().text_xs().child("Tirar este trecho do arquivo?"))
                        .child(
                            Button::new(("confirm-block", index))
                                .danger()
                                .xsmall()
                                .label("Desfazer")
                                .accessibility_label("Confirmar desfazer trecho")
                                .on_click(apply(LineAction::Discard)),
                        )
                        .child(
                            Button::new(("keep-block", index))
                                .ghost()
                                .xsmall()
                                .label("Cancelar")
                                .on_click(ask(None)),
                        ),
                    (false, false) => row
                        .child(
                            button("stage-block", "Preparar trecho", AppIcon::Add)
                                .on_click(apply(LineAction::Stage)),
                        )
                        .child(
                            button("undo-block", "Desfazer trecho", AppIcon::Undo)
                                .on_click(ask(Some(index))),
                        ),
                };
                div().child(row)
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(old: &[usize], new: &[usize]) -> Lines {
        Lines { old: old.iter().copied().collect(), new: new.iter().copied().collect() }
    }

    /// Line 2 changed, two lines came after the 4th and the 6th left.
    fn blocks() -> Vec<Block> {
        vec![
            Block { old: 2..3, new: 2..3 },
            Block { old: 5..5, new: 5..7 },
            Block { old: 6..7, new: 8..8 },
        ]
    }

    #[test]
    fn a_selection_on_one_side_takes_its_pairs_when_side_by_side() {
        let range = DiffLineRange::new("a", DiffSide::Modified, 5, 1);
        assert_eq!(selected_lines(&blocks(), &range, DiffMode::Split), lines(&[2], &[2, 5]));
        assert_eq!(selected_lines(&blocks(), &range, DiffMode::Unified), lines(&[], &[2, 5]));
        let range = DiffLineRange::new("a", DiffSide::Original, 1, 9);
        assert_eq!(selected_lines(&blocks(), &range, DiffMode::Split), lines(&[2, 6], &[2]));
    }

    #[test]
    fn a_selection_across_sides_follows_the_patch() {
        let across = |start, end| {
            DiffLineRange::new("a", DiffSide::Original, start, end)
                .with_end_side(DiffSide::Modified)
        };
        let unified = DiffMode::Unified;
        assert_eq!(selected_lines(&blocks(), &across(2, 2), unified), lines(&[2], &[2]));
        assert_eq!(selected_lines(&blocks(), &across(2, 5), unified), lines(&[2], &[2, 5]));
        // From line 6 of before, up to line 5 of now.
        assert_eq!(selected_lines(&blocks(), &across(6, 5), unified), lines(&[6], &[5, 6]));
        assert_eq!(selected_lines(&blocks(), &across(3, 4), unified), lines(&[], &[]));
    }
}
