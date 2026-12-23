//! The lines that join the commits of the history, as in `git log --graph`. No IO.

/// How a line crosses the row of a commit. Columns start at 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edge {
    /// Goes by, from the top to the bottom.
    Past { column: usize, color: usize },
    /// Comes from the top and ends at the commit.
    In { column: usize, color: usize },
    /// Leaves the commit to the bottom, towards a parent.
    Out { column: usize, color: usize },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GraphRow {
    /// Where the commit is.
    pub column: usize,
    /// Grows without limit: who paints wraps it around the colors there are.
    pub color: usize,
    pub edges: Vec<Edge>,
}

impl GraphRow {
    /// How many columns the row takes.
    pub fn width(&self) -> usize {
        let columns = self.edges.iter().map(|edge| match edge {
            Edge::Past { column, .. } | Edge::In { column, .. } | Edge::Out { column, .. } => {
                *column
            }
        });
        columns.chain([self.column]).max().unwrap_or_default() + 1
    }
}

/// A line waiting for a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Lane {
    hash: String,
    color: usize,
}

/// The state between rows, so that a new page goes on from the last one.
#[derive(Debug, Clone, Default)]
pub struct Graph {
    lanes: Vec<Option<Lane>>,
    next_color: usize,
}

impl Graph {
    /// Adds the next commit of the list, which has children before parents.
    pub fn push(&mut self, hash: &str, parents: &[String]) -> GraphRow {
        let waiting: Vec<usize> = self
            .lanes
            .iter()
            .enumerate()
            .filter(|(_, lane)| lane.as_ref().is_some_and(|lane| lane.hash == hash))
            .map(|(column, _)| column)
            .collect();
        let (column, color) = match waiting.first() {
            Some(first) => {
                let color = self.lanes[*first].as_ref().map_or(0, |lane| lane.color);
                (*first, color)
            }
            // The tip of a branch.
            None => (self.free_column(), self.new_color()),
        };
        let mut edges = Vec::new();
        for column in waiting {
            if let Some(lane) = self.lanes[column].take() {
                edges.push(Edge::In { column, color: lane.color });
            }
        }
        let passing = self.lanes.iter().enumerate();
        edges.extend(
            passing.filter_map(|(column, lane)| {
                Some(Edge::Past { column, color: lane.as_ref()?.color })
            }),
        );
        for (index, parent) in parents.iter().enumerate() {
            let known = self
                .lanes
                .iter()
                .position(|lane| lane.as_ref().is_some_and(|lane| lane.hash == *parent));
            let (to, color) = match (index, known) {
                // The first parent goes on in the same line, even if another one also waits for it:
                // they meet at the parent, and the main branch stays straight.
                (0, _) => (column, color),
                (_, Some(to)) => (to, self.lanes[to].as_ref().map_or(color, |lane| lane.color)),
                (_, None) => (self.free_column(), self.new_color()),
            };
            self.put(to, Lane { hash: parent.clone(), color });
            edges.push(Edge::Out { column: to, color });
        }
        while self.lanes.last().is_some_and(Option::is_none) {
            self.lanes.pop();
        }
        GraphRow { column, color, edges }
    }

    fn free_column(&self) -> usize {
        self.lanes.iter().position(Option::is_none).unwrap_or(self.lanes.len())
    }

    fn new_color(&mut self) -> usize {
        self.next_color += 1;
        self.next_color - 1
    }

    fn put(&mut self, column: usize, lane: Lane) {
        if column >= self.lanes.len() {
            self.lanes.resize(column + 1, None);
        }
        self.lanes[column] = Some(lane);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each commit is its letter and its parents, as in `M:AB`.
    fn rows(history: &[&str]) -> Vec<GraphRow> {
        let mut graph = Graph::default();
        let rows = history.iter().map(|commit| {
            let (hash, parents) = commit.split_once(':').unwrap();
            let parents: Vec<String> = parents.chars().map(String::from).collect();
            graph.push(hash, &parents)
        });
        rows.collect()
    }

    fn columns(rows: &[GraphRow]) -> Vec<usize> {
        rows.iter().map(|row| row.column).collect()
    }

    #[test]
    fn a_straight_history_is_one_line() {
        let rows = rows(&["C:B", "B:A", "A:"]);
        assert_eq!(columns(&rows), [0, 0, 0]);
        assert_eq!(rows[0].edges, [Edge::Out { column: 0, color: 0 }]);
        assert_eq!(
            rows[1].edges,
            [Edge::In { column: 0, color: 0 }, Edge::Out { column: 0, color: 0 }]
        );
        assert_eq!(rows[2].edges, [Edge::In { column: 0, color: 0 }]);
    }

    #[test]
    fn a_merge_opens_a_line_that_closes_where_the_branch_started() {
        let rows = rows(&["M:BX", "X:A", "B:A", "A:"]);
        assert_eq!(columns(&rows), [0, 1, 0, 0]);
        assert_eq!(
            rows[0].edges,
            [Edge::Out { column: 0, color: 0 }, Edge::Out { column: 1, color: 1 }]
        );
        assert!(rows[1].edges.contains(&Edge::Past { column: 0, color: 0 }));
        // Both lines meet at A, and the main one did not move.
        let meeting = [Edge::In { column: 0, color: 0 }, Edge::In { column: 1, color: 1 }];
        assert_eq!(rows[3].edges, meeting);
    }

    #[test]
    fn an_octopus_has_one_line_for_each_parent() {
        let rows = rows(&["M:ABC", "C:Z", "B:Z", "A:Z", "Z:"]);
        assert_eq!(rows[0].width(), 3);
        let out = |edge: &&Edge| matches!(edge, Edge::Out { .. });
        assert_eq!(rows[0].edges.iter().filter(out).count(), 3);
        assert_eq!(columns(&rows)[1..4], [2, 1, 0]);
    }

    #[test]
    fn a_column_left_by_a_branch_is_used_again() {
        // Two branches, one after the other.
        let rows = rows(&["F:EX", "X:E", "E:DY", "Y:D", "D:"]);
        assert!(rows.iter().all(|row| row.width() <= 2), "{rows:?}");
        // With another color, to tell them apart.
        assert_ne!(rows[1].color, rows[3].color);
    }

    #[test]
    fn unrelated_histories_do_not_touch() {
        let rows = rows(&["B:A", "Z:Y", "A:", "Y:"]);
        assert_eq!(columns(&rows), [0, 1, 0, 1]);
        assert_eq!(rows[3].edges, [Edge::In { column: 1, color: 1 }]);
    }
}
