//! Outlining, as Visual Studio's "Estrutura de Tópicos": the regions that collapse, their labels,
//! the headers of the sticky scroll and the folds kept in the session.
//!
//! C# regions come from the same lexer as the bracket pairs (strings and comments do not count),
//! plus `#region`, blocks of `using` and comments of several lines. It runs in milliseconds even
//! in files of thousands of lines and needs no server, so a file opens already with its ⊟.

use serde::{Deserialize, Serialize};

use super::brackets::{Brackets, Syntax};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RegionKind {
    Namespace,
    Type,
    Member,
    /// `#region Nome` … `#endregion`.
    Region,
    Usings,
    Comment,
    /// `if`, `for`, `while`, `switch`, `try`… and any other braces.
    Block,
    /// "Ocultar seleção" (Ctrl+M, Ctrl+H).
    Manual,
}

impl RegionKind {
    /// Whether the region is a scope the sticky scroll shows.
    fn is_scope(self) -> bool {
        matches!(self, Self::Namespace | Self::Type | Self::Member | Self::Block)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Region {
    pub kind: RegionKind,
    /// First line, which stays visible when collapsed, starting at 0.
    pub start_line: u32,
    /// Last line, hidden with the rest.
    pub end_line: u32,
    /// Text of the collapsed marker: the `#region` name, `using ...` or `...`.
    pub label: String,
    /// The line that names the scope, for the sticky scroll.
    pub header_line: u32,
}

/// Regions of a C# file, sorted by start line, one per start line (the outermost wins).
pub fn csharp_regions(text: &str) -> Vec<Region> {
    let lines: Vec<&str> =
        text.split('\n').map(|line| line.strip_suffix('\r').unwrap_or(line)).collect();
    let line_of = line_index(text);
    let mut regions = Vec::new();

    let brackets = Brackets::scan(text, Syntax::CSharp);
    for pair in brackets.pairs.iter().filter(|pair| text.as_bytes()[pair.open] == b'{') {
        let (open_line, close_line) = (line_of(pair.open), line_of(pair.close));
        if open_line >= close_line {
            continue;
        }
        // Allman style: `{` alone on its line belongs to the line above.
        let header = match lines[open_line as usize].trim() {
            "{" => previous_code_line(&lines, open_line).unwrap_or(open_line),
            _ => open_line,
        };
        let kind = classify(lines[header as usize]);
        regions.push(Region {
            kind,
            start_line: header,
            end_line: close_line,
            label: "...".to_owned(),
            header_line: header,
        });
    }

    let mut open_regions: Vec<(u32, String)> = Vec::new();
    let mut usings: Option<(u32, u32)> = None;
    let mut comment: Option<(u32, u32, String)> = None;
    let mut block_comment: Option<u32> = None;
    for (index, line) in lines.iter().enumerate() {
        let index = index as u32;
        let trimmed = line.trim();
        if let Some(start) = block_comment {
            if trimmed.contains("*/") {
                block_comment = None;
                if index > start {
                    regions.push(comment_region(start, index, lines[start as usize]));
                }
            }
            continue;
        }
        if let Some(name) = trimmed.strip_prefix("#region") {
            let name = name.trim();
            open_regions.push((
                index,
                if name.is_empty() { "#region".to_owned() } else { name.to_owned() },
            ));
        } else if trimmed.starts_with("#endregion")
            && let Some((start, label)) = open_regions.pop()
        {
            regions.push(Region {
                kind: RegionKind::Region,
                start_line: start,
                end_line: index,
                label,
                header_line: start,
            });
        }
        let is_using = (trimmed.starts_with("using ") || trimmed.starts_with("global using "))
            && trimmed.ends_with(';');
        usings = match (usings, is_using) {
            (Some((start, _)), true) => Some((start, index)),
            (None, true) => Some((index, index)),
            (Some(run), false) if trimmed.is_empty() => Some(run),
            (Some((start, end)), false) => {
                push_usings(&mut regions, start, end);
                None
            }
            (None, false) => None,
        };
        let is_line_comment = trimmed.starts_with("//");
        comment = match (comment, is_line_comment) {
            (Some((start, _, first)), true) => Some((start, index, first)),
            (None, true) => Some((index, index, trimmed.to_owned())),
            (Some((start, end, first)), false) => {
                if end > start {
                    regions.push(comment_region(start, end, &first));
                }
                None
            }
            (None, false) => None,
        };
        if trimmed.starts_with("/*") && !trimmed.contains("*/") {
            block_comment = Some(index);
        }
    }
    if let Some((start, end)) = usings {
        push_usings(&mut regions, start, end);
    }
    if let Some((start, end, first)) = comment.filter(|(start, end, _)| end > start) {
        regions.push(comment_region(start, end, &first));
    }
    dedupe(regions)
}

fn push_usings(regions: &mut Vec<Region>, start: u32, end: u32) {
    if end > start {
        regions.push(Region {
            kind: RegionKind::Usings,
            start_line: start,
            end_line: end,
            label: "using ...".to_owned(),
            header_line: start,
        });
    }
}

fn comment_region(start: u32, end: u32, first: &str) -> Region {
    let first = first.trim();
    let label = if first.starts_with("///") {
        format!("{} ...", first.split_whitespace().take(2).collect::<Vec<_>>().join(" "))
    } else if first.starts_with("//") {
        "// ...".to_owned()
    } else {
        "/* ... */".to_owned()
    };
    Region {
        kind: RegionKind::Comment,
        start_line: start,
        end_line: end,
        label,
        header_line: start,
    }
}

/// Sorts by start line and keeps one region per start line, the one that ends last.
fn dedupe(mut regions: Vec<Region>) -> Vec<Region> {
    regions.sort_by(|a, b| a.start_line.cmp(&b.start_line).then(b.end_line.cmp(&a.end_line)));
    regions.dedup_by_key(|region| region.start_line);
    regions
}

fn previous_code_line(lines: &[&str], line: u32) -> Option<u32> {
    (0..line).rev().find(|&at| {
        let trimmed = lines[at as usize].trim();
        !trimmed.is_empty() && !trimmed.starts_with("//") && !trimmed.starts_with('[')
    })
}

fn classify(header: &str) -> RegionKind {
    let words: Vec<&str> = header
        .split(|c: char| !c.is_alphanumeric() && c != '_')
        .filter(|word| !word.is_empty())
        .collect();
    let has = |word: &str| words.contains(&word);
    let first = words.first().copied().unwrap_or_default();
    if has("namespace") {
        RegionKind::Namespace
    } else if ["class", "struct", "interface", "enum", "record"].iter().any(|word| has(word)) {
        RegionKind::Type
    } else if [
        "if",
        "else",
        "for",
        "foreach",
        "while",
        "do",
        "switch",
        "try",
        "catch",
        "finally",
        "lock",
        "using",
        "fixed",
        "checked",
        "unchecked",
        "unsafe",
        "case",
        "default",
    ]
    .contains(&first)
        || header.trim_end().ends_with("=>")
        || header.trim_start().starts_with('{')
        || header.trim_end().ends_with('=')
        || header.contains("= new")
    {
        RegionKind::Block
    } else {
        RegionKind::Member
    }
}

/// The function that tells which line (starting at 0) holds a byte offset.
fn line_index(text: &str) -> impl Fn(usize) -> u32 + '_ {
    let starts: Vec<usize> =
        std::iter::once(0).chain(text.match_indices('\n').map(|(at, _)| at + 1)).collect();
    move |offset| (starts.partition_point(|&start| start <= offset) - 1) as u32
}

/// The smallest region that holds `line`: what Ctrl+M, Ctrl+M toggles.
pub fn region_at(regions: &[Region], line: u32) -> Option<&Region> {
    regions
        .iter()
        .filter(|region| region.start_line <= line && line <= region.end_line)
        .min_by_key(|region| region.end_line - region.start_line)
}

/// The start lines to collapse for "Recolher até definições": members and doc comments; types
/// and namespaces stay open.
pub fn collapse_to_definitions(regions: &[Region]) -> Vec<u32> {
    regions
        .iter()
        .filter(|region| {
            region.kind == RegionKind::Member
                || region.kind == RegionKind::Comment && region.label.starts_with("///")
        })
        .map(|region| region.start_line)
        .collect()
}

/// Header lines the sticky scroll shows when `first_visible` is the top line: the scopes that
/// hold it and whose header went off screen, outermost first, at most `max` (the innermost).
pub fn sticky_headers(regions: &[Region], first_visible: u32, max: usize) -> Vec<u32> {
    let mut shown: Vec<&Region> = regions
        .iter()
        .filter(|region| region.kind.is_scope())
        .filter(|region| region.header_line < first_visible && first_visible <= region.end_line)
        .collect();
    shown.sort_by_key(|region| region.header_line);
    shown.dedup_by_key(|region| region.header_line);
    // A scope that ends under the sticky lines would cover its own end: it is pushed out, as the
    // innermost scopes leave when their closing brace scrolls up.
    while shown.last().is_some_and(|last| last.end_line < first_visible + shown.len() as u32) {
        shown.pop();
    }
    let skip = shown.len().saturating_sub(max);
    shown[skip..].iter().map(|region| region.header_line).collect()
}

/// A collapsed region kept in the session: its line and a hash of that line's text, so a fold is
/// not applied to a line that changed outside Olaria.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FoldMark {
    pub line: u32,
    pub hash: u64,
}

impl FoldMark {
    pub fn new(text: &str, line: u32) -> Option<Self> {
        let content = text.split('\n').nth(line as usize)?;
        Some(Self { line, hash: line_hash(content) })
    }

    /// Whether the line still has the text it had when the fold was saved.
    pub fn matches(&self, text: &str) -> bool {
        text.split('\n').nth(self.line as usize).is_some_and(|line| line_hash(line) == self.hash)
    }
}

/// FNV-1a of the line without its end and the spaces around it.
fn line_hash(line: &str) -> u64 {
    line.trim().bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEDIDO: &str = "\
using System;
using System.Linq;

namespace Loja.Servicos
{
    /// <summary>
    /// Serviço de pedidos.
    /// </summary>
    public class PedidoServico
    {
        #region Campos
        private int total;
        private string nome = \"{ não conta }\";
        #endregion

        public async Task Salvar(Pedido p)
        {
            if (p.Itens.Count == 0)
            {
                return;
            }
        }

        /* comentário
           de várias linhas */
        public int Total { get; set; }
    }
}
";

    fn kinds(regions: &[Region]) -> Vec<(RegionKind, u32, u32)> {
        regions.iter().map(|region| (region.kind, region.start_line, region.end_line)).collect()
    }

    #[test]
    fn csharp_has_every_kind_of_region() {
        let regions = csharp_regions(PEDIDO);
        assert_eq!(
            kinds(&regions),
            [
                (RegionKind::Usings, 0, 1),
                (RegionKind::Namespace, 3, 27),
                (RegionKind::Comment, 5, 7),
                (RegionKind::Type, 8, 26),
                (RegionKind::Region, 10, 13),
                (RegionKind::Member, 15, 21),
                (RegionKind::Block, 17, 20),
                (RegionKind::Comment, 23, 24),
            ]
        );
        assert_eq!(regions[4].label, "Campos");
        assert_eq!(regions[0].label, "using ...");
        assert_eq!(regions[2].label, "/// <summary> ...");
    }

    #[test]
    fn k_and_r_braces_start_on_the_header() {
        let regions = csharp_regions("class A {\n    void B() {\n        x();\n    }\n}\n");
        assert_eq!(kinds(&regions), [(RegionKind::Type, 0, 4), (RegionKind::Member, 1, 3)]);
    }

    #[test]
    fn the_region_at_a_line_is_the_smallest() {
        let regions = csharp_regions(PEDIDO);
        assert_eq!(region_at(&regions, 19).map(|region| region.kind), Some(RegionKind::Block));
        assert_eq!(region_at(&regions, 16).map(|region| region.kind), Some(RegionKind::Member));
        assert_eq!(region_at(&regions, 12).map(|region| region.label.as_str()), Some("Campos"));
        assert!(region_at(&regions, 2).is_none());
    }

    #[test]
    fn collapse_to_definitions_keeps_types_open() {
        let regions = csharp_regions(PEDIDO);
        assert_eq!(collapse_to_definitions(&regions), [5, 15]);
    }

    #[test]
    fn sticky_headers_are_the_scopes_off_screen() {
        let regions = csharp_regions(PEDIDO);
        // Line 16 at the top: namespace, class and method went off screen.
        assert_eq!(sticky_headers(&regions, 16, 5), [3, 8, 15]);
        assert_eq!(sticky_headers(&regions, 16, 2), [8, 15]);
        assert_eq!(sticky_headers(&regions, 0, 5), Vec::<u32>::new());
        assert_eq!(sticky_headers(&regions, 10, 5), [3, 8]);
        // Near the method's end, it and its `if` leave so as not to cover the closing brace.
        assert_eq!(sticky_headers(&regions, 19, 5), [3, 8]);
    }

    #[test]
    fn fold_marks_notice_changed_lines() {
        let mark = FoldMark::new(PEDIDO, 10).unwrap();
        assert!(mark.matches(PEDIDO));
        assert!(!mark.matches(&PEDIDO.replace("#region Campos", "#region Outros")));
        assert!(FoldMark::new(PEDIDO, 999).is_none());
    }
}
