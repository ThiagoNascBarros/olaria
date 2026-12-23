//! "Pilhas Paralelas": the stacks of all threads as a tree, where threads that went through the
//! same calls share a box.

/// A call of a thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Call {
    pub name: String,
    /// Without source: .NET itself or a library.
    pub is_external: bool,
}

/// A call in a box, and where it is in the stack of each thread.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedCall<T> {
    pub name: String,
    pub is_external: bool,
    pub at: Vec<(T, usize)>,
}

/// A stretch of stack that some threads have in common.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group<T> {
    /// The most recent call first, as in the stack.
    pub calls: Vec<SharedCall<T>>,
    pub threads: Vec<T>,
    /// The box these calls came from. Always before this one in the list.
    pub parent: Option<usize>,
}

pub const EXTERNAL: &str = "[Código externo]";

/// Puts together the stacks, each one with the most recent call first.
pub fn merge<T: Copy + PartialEq>(stacks: &[(T, Vec<Call>)]) -> Vec<Group<T>> {
    // From the first call on, with each run of external code as a single call.
    let paths: Vec<_> = stacks
        .iter()
        .map(|(thread, calls)| {
            let mut path: Vec<SharedCall<T>> = Vec::new();
            for (index, call) in calls.iter().enumerate().rev() {
                match path.last_mut().filter(|last| last.is_external && call.is_external) {
                    Some(last) => last.at = vec![(*thread, index)],
                    None => path.push(SharedCall {
                        name: if call.is_external { EXTERNAL.into() } else { call.name.clone() },
                        is_external: call.is_external,
                        at: vec![(*thread, index)],
                    }),
                }
            }
            (*thread, path)
        })
        .filter(|(_, path)| !path.is_empty())
        .collect();
    let mut groups = Vec::new();
    let paths: Vec<_> = paths.iter().map(|(thread, path)| (*thread, path.as_slice())).collect();
    split(&paths, None, &mut groups);
    groups
}

/// Adds a box for each different way the paths go on.
fn split<T: Copy + PartialEq>(
    paths: &[(T, &[SharedCall<T>])],
    parent: Option<usize>,
    groups: &mut Vec<Group<T>>,
) {
    let mut rest: Vec<_> = paths.iter().filter(|(_, path)| !path.is_empty()).copied().collect();
    while let Some(first) = rest.first().and_then(|(_, path)| path.first()) {
        let is_same = |path: &[SharedCall<T>], depth: usize, call: &SharedCall<T>| {
            path.get(depth)
                .is_some_and(|it| (&it.name, it.is_external) == (&call.name, call.is_external))
        };
        let (together, others): (Vec<_>, Vec<_>) =
            rest.iter().copied().partition(|(_, path)| is_same(path, 0, first));
        rest = others;
        let Some((_, path)) = together.first() else { return };
        let shared = path.iter().enumerate();
        let length = shared
            .take_while(|(depth, call)| together.iter().all(|(_, it)| is_same(it, *depth, call)))
            .count();
        let calls = path.iter().take(length).enumerate().rev().map(|(depth, call)| SharedCall {
            at: together
                .iter()
                .flat_map(|(_, it)| it.get(depth))
                .flat_map(|it| &it.at)
                .copied()
                .collect(),
            ..call.clone()
        });
        let index = groups.len();
        groups.push(Group {
            calls: calls.collect(),
            threads: together.iter().map(|(thread, _)| *thread).collect(),
            parent,
        });
        let after: Vec<_> = together
            .iter()
            .map(|(thread, path)| (*thread, path.get(length..).unwrap_or_default()))
            .collect();
        split(&after, Some(index), groups);
    }
}

/// Where a box or a line is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Area {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

/// Places the boxes in layers, each one centered over the ones that came from it.
pub fn layout<T>(groups: &[Group<T>], sizes: &[(f32, f32)], gap: f32) -> Vec<Area> {
    let children = |parent: Option<usize>| {
        let is_child = move |(_, group): &(usize, &Group<T>)| group.parent == parent;
        groups.iter().enumerate().filter(is_child).map(|(index, _)| index)
    };
    let size = |index: usize| sizes.get(index).copied().unwrap_or_default();
    // Children come after the parent: from the end on, the ones below are already known.
    let mut widths = vec![0_f32; groups.len()];
    for index in (0..groups.len()).rev() {
        let below: Vec<_> =
            children(Some(index)).map(|child| widths.get(child).copied().unwrap_or(0.)).collect();
        let below = below.iter().sum::<f32>() + gap * below.len().saturating_sub(1) as f32;
        if let Some(width) = widths.get_mut(index) {
            *width = below.max(size(index).0);
        }
    }
    let mut areas = vec![Area::default(); groups.len()];
    let mut waiting = vec![(None, 0., 0.)];
    while let Some((parent, left, top)) = waiting.pop() {
        let mut left: f32 = left;
        for index in children(parent) {
            let (width, height) = size(index);
            let room = widths.get(index).copied().unwrap_or(width);
            let area = Area { x: left + (room - width) / 2., y: top, width, height };
            if let Some(place) = areas.get_mut(index) {
                *place = area;
            }
            let below = children(Some(index)).filter_map(|child| widths.get(child));
            let count = below.clone().count().saturating_sub(1) as f32;
            let below = below.sum::<f32>() + gap * count;
            waiting.push((Some(index), left + (room - below) / 2., top + height + gap));
            left += room + gap;
        }
    }
    areas
}

/// The lines between the boxes: down, across and down again.
pub fn links<T>(groups: &[Group<T>], areas: &[Area], gap: f32, thickness: f32) -> Vec<Area> {
    let mut lines = Vec::new();
    for (group, to) in groups.iter().zip(areas) {
        let Some(from) = group.parent.and_then(|parent| areas.get(parent)) else { continue };
        let (start, end) = (from.x + from.width / 2., to.x + to.width / 2.);
        let (top, middle) = (from.y + from.height, to.y - gap / 2.);
        let line = |x, y, width, height| Area { x, y, width, height };
        lines.push(line(start, top, thickness, middle - top));
        lines.push(line(start.min(end), middle, (start - end).abs() + thickness, thickness));
        lines.push(line(end, middle, thickness, to.y - middle));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(text: &str) -> Vec<Call> {
        let call = |name: &str| Call { name: name.into(), is_external: name.starts_with("Sys") };
        text.split(' ').map(call).collect()
    }

    fn example() -> Vec<Group<i64>> {
        merge(&[
            (1, stack("Loja.Esperar Program.Main")),
            (2, stack("Loja.Somar Loja.Processar System.B System.A")),
            (3, stack("Loja.Somar Loja.Processar System.C System.A")),
            (4, stack("System.Wait System.Pool")),
            (5, stack("Loja.Ler Loja.Processar System.A")),
            (6, Vec::new()),
        ])
    }

    #[test]
    fn threads_on_the_same_path_share_a_box() {
        let groups = example();
        let shown: Vec<_> = groups
            .iter()
            .map(|group| {
                let calls: Vec<_> = group.calls.iter().map(|call| call.name.as_str()).collect();
                (calls.join(" "), group.threads.clone(), group.parent)
            })
            .collect();
        assert_eq!(
            shown,
            [
                ("Loja.Esperar Program.Main".into(), vec![1], None),
                (EXTERNAL.into(), vec![2, 3, 4, 5], None),
                ("Loja.Processar".into(), vec![2, 3, 5], Some(1)),
                ("Loja.Somar".into(), vec![2, 3], Some(2)),
                ("Loja.Ler".into(), vec![5], Some(2)),
            ]
        );
        // The external code is known by its most recent call.
        assert_eq!(groups[1].calls[0].at, [(2, 2), (3, 2), (4, 0), (5, 2)]);
        assert_eq!(groups[2].calls[0].at, [(2, 1), (3, 1), (5, 1)]);
    }

    #[test]
    fn boxes_do_not_overlap_and_the_lines_meet_them() {
        let groups = example();
        let sizes = [(200., 60.), (120., 40.), (150., 40.), (300., 40.), (100., 40.)];
        let areas = layout(&groups, &sizes, 20.);
        for (index, a) in areas.iter().enumerate() {
            for b in &areas[index + 1..] {
                let apart = a.x + a.width <= b.x
                    || b.x + b.width <= a.x
                    || a.y + a.height <= b.y
                    || b.y + b.height <= a.y;
                assert!(apart, "{a:?} {b:?}");
            }
        }
        // The parent is centered over both children.
        let center = |area: Area| area.x + area.width / 2.;
        assert_eq!(center(areas[1]), center(areas[2]));
        assert_eq!(center(areas[2]), (areas[3].x + areas[4].x + areas[4].width) / 2.);
        assert_eq!(links(&groups, &areas, 20., 2.).len(), 9);
        assert!(layout::<i64>(&[], &[], 20.).is_empty());
    }
}
