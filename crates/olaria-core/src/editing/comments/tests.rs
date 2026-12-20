use std::path::Path;

use super::*;
use crate::editing::line_ops::tests::run;

fn style(name: &str) -> CommentStyle {
    CommentStyle::for_path(Path::new(name)).unwrap()
}

#[test]
fn markers_by_file() {
    assert_eq!(style("A.cs").line, Some("//"));
    assert_eq!(style("App.csproj").block, Some(("<!--", "-->")));
    assert_eq!(style("App.csproj").line, None);
    assert_eq!(style("ci.yml").line, Some("#"));
    assert_eq!(style(".editorconfig").line, Some("#"));
    assert_eq!(style("q.sql").line, Some("--"));
    assert_eq!(style("site.css").line, None);
    assert_eq!(CommentStyle::for_path(Path::new("notes.txt")), None);
}

#[test]
fn comment_csharp_at_the_smallest_indent() {
    let cs = style("A.cs");
    let on = |text: &str, sels: &[Sel]| comment(text, sels, &cs, true);
    assert_eq!(
        run("[    if (a)\n    {\n\n        b();\n    }\n]", on),
        "[    // if (a)\n    // {\n\n    //     b();\n    // }\n]"
    );
    // A cursor comments its line and stays on the same code.
    assert_eq!(run("  x|y\n", on), "  // x|y\n");
    // Tabs are kept.
    assert_eq!(run("\tx|\r\n\ty|\r\n", on), "\t// x|\r\n\t// y|\r\n");
}

#[test]
fn part_of_a_line_gets_a_block_comment() {
    let cs = style("A.cs");
    let on = |text: &str, sels: &[Sel]| comment(text, sels, &cs, true);
    let off = |text: &str, sels: &[Sel]| comment(text, sels, &cs, false);
    assert_eq!(run("f(a, [b]);", on), "f(a, [/* b */]);");
    assert_eq!(run("f(a, [/* b */]);", off), "f(a, [b]);");
}

#[test]
fn uncomment_removes_the_marker_and_one_space() {
    let cs = style("A.cs");
    let off = |text: &str, sels: &[Sel]| comment(text, sels, &cs, false);
    assert_eq!(run("[  // a\n  //b\n  c\n]", off), "[  a\n  b\n  c\n]");
}

#[test]
fn toggle_comments_only_when_some_line_is_not_commented() {
    let cs = style("A.cs");
    let toggle = |text: &str, sels: &[Sel]| toggle_line_comment(text, sels, &cs);
    assert_eq!(run("[// a\nb]", toggle), "[// // a\n// b]");
    assert_eq!(run("[// a\n// b]", toggle), "[a\nb]");
}

#[test]
fn xml_yaml_and_sql() {
    let xml = style("App.csproj");
    let on = |text: &str, sels: &[Sel]| comment(text, sels, &xml, true);
    let off = |text: &str, sels: &[Sel]| comment(text, sels, &xml, false);
    assert_eq!(run("  <A />|\n", on), "  <!-- <A /> -->|\n");
    assert_eq!(run("  <!-- <A /> -->|\n", off), "  <A />|\n");

    let yaml = style("ci.yaml");
    let toggle = |text: &str, sels: &[Sel]| toggle_line_comment(text, sels, &yaml);
    assert_eq!(run("[a: 1\n  b: 2]", toggle), "[# a: 1\n#   b: 2]");
    assert_eq!(run("[# a: 1\n#   b: 2]", toggle), "[a: 1\n  b: 2]");

    let sql = style("q.sql");
    let on = |text: &str, sels: &[Sel]| comment(text, sels, &sql, true);
    assert_eq!(run("select 1|", on), "-- select 1|");
}

#[test]
fn toggle_block_comment_around_selection_or_line() {
    let cs = style("A.cs");
    let toggle = |text: &str, sels: &[Sel]| toggle_block_comment(text, sels, &cs);
    assert_eq!(run("  a|b;\n", toggle), "  /* a|b; */\n");
    assert_eq!(run("  /* a|b; */\n", toggle), "  a|b;\n");
    assert_eq!(run("[x\ny]", toggle), "[/* x\ny */]");
    let yaml = style("a.yml");
    let toggle = |text: &str, sels: &[Sel]| toggle_block_comment(text, sels, &yaml);
    assert_eq!(run("a|", toggle), "# a|");
}
