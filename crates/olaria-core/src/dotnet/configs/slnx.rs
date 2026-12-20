//! `<Configurations>` and the configuration rules inside each `<Project>` of a `.slnx`.

use std::path::Path;

use roxmltree::{Document, Node};

use super::{
    ANY_CPU, BuildConfig, ConfigError, ProjectConfig, SolutionConfigs, project_path, same_platform,
};

const RULES: [&str; 3] = ["BuildType", "Platform", "Build"];

fn parse(text: &str) -> Result<Document<'_>, ConfigError> {
    let document =
        Document::parse(text).map_err(|error| ConfigError::Invalid(error.to_string()))?;
    if !document.root_element().has_tag_name("Solution") {
        return Err(ConfigError::Invalid("falta o elemento Solution".into()));
    }
    Ok(document)
}

fn project_nodes<'a>(document: &'a Document<'a>) -> impl Iterator<Item = Node<'a, 'a>> {
    document.root_element().descendants().filter(|node| node.has_tag_name("Project"))
}

/// `Debug|*` matches `Debug|x64`; a missing pattern matches everything.
fn matches(pattern: Option<&str>, pair: &BuildConfig) -> bool {
    let Some(pattern) = pattern else { return true };
    let (configuration, platform) = pattern.split_once('|').unwrap_or((pattern, "*"));
    let fits = |want: &str, have: &str| want == "*" || want.eq_ignore_ascii_case(have);
    fits(configuration.trim(), &pair.configuration)
        && (platform.trim() == "*" || same_platform(platform.trim(), &pair.platform))
}

pub(super) fn read(text: &str, root: &Path) -> Result<SolutionConfigs, ConfigError> {
    let document = parse(text)?;
    let projects: Vec<_> = project_nodes(&document)
        .filter_map(|node| node.attribute("Path"))
        .map(|path| project_path(root, path))
        .collect();
    let mut configs = SolutionConfigs::implicit(projects);
    if let Some(block) =
        document.root_element().children().find(|n| n.has_tag_name("Configurations"))
    {
        let names = |tag: &str| -> Vec<String> {
            block
                .children()
                .filter(|node| node.has_tag_name(tag))
                .filter_map(|node| node.attribute("Name"))
                .map(str::to_owned)
                .collect()
        };
        let (types, platforms) = (names("BuildType"), names("Platform"));
        if !types.is_empty() {
            configs.configurations = types;
        }
        configs.platforms = match platforms.is_empty() {
            true => vec![ANY_CPU.into()],
            false => platforms,
        };
        configs.implicit = false;
    }
    let pairs = configs.pairs();
    for node in project_nodes(&document) {
        let Some(path) = node.attribute("Path") else { continue };
        let file = project_path(root, path);
        let rules: Vec<Node> = node
            .children()
            .filter(|child| RULES.iter().any(|tag| child.has_tag_name(*tag)))
            .collect();
        if rules.is_empty() {
            continue;
        }
        for pair in &pairs {
            let mut used = ProjectConfig { config: pair.clone(), build: true };
            for rule in rules.iter().filter(|rule| matches(rule.attribute("Solution"), pair)) {
                let Some(value) = rule.attribute("Project") else { continue };
                match rule.tag_name().name() {
                    "BuildType" => used.config.configuration = value.to_owned(),
                    "Platform" => used.config.platform = value.to_owned(),
                    _ => used.build = !value.eq_ignore_ascii_case("false"),
                }
            }
            if used != (ProjectConfig { config: pair.clone(), build: true }) {
                configs.mapping.insert((pair.clone(), file.clone()), used);
            }
        }
    }
    Ok(configs)
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('"', "&quot;").replace('<', "&lt;").replace('>', "&gt;")
}

/// The spaces before `at` on its line.
fn indent_at(text: &str, at: usize) -> &str {
    let start = text[..at].rfind('\n').map_or(0, |index| index + 1);
    let before = &text[start..at];
    &before[..before.len() - before.trim_start().len()]
}

pub(super) fn write(
    text: &str,
    root: &Path,
    configs: &SolutionConfigs,
) -> Result<String, ConfigError> {
    let document = parse(text)?;
    let newline = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let mut edits: Vec<(std::ops::Range<usize>, String)> = Vec::new();

    let solution = document.root_element();
    let existing = solution.children().find(|node| node.has_tag_name("Configurations"));
    if !(configs.implicit && existing.is_none()) {
        let first = solution.children().find(Node::is_element);
        let indent = match (existing, first) {
            (Some(node), _) | (None, Some(node)) => indent_at(text, node.range().start).to_owned(),
            (None, None) => "  ".into(),
        };
        let inner = format!("{indent}  ");
        let mut block = vec!["<Configurations>".to_owned()];
        block.extend(
            configs
                .configurations
                .iter()
                .map(|name| format!("{inner}<BuildType Name=\"{}\" />", escape(name))),
        );
        block.extend(
            configs
                .platforms
                .iter()
                .map(|name| format!("{inner}<Platform Name=\"{}\" />", escape(name))),
        );
        block.push(format!("{indent}</Configurations>"));
        let block = block.join(newline);
        match (existing, first) {
            (Some(node), _) => edits.push((node.range(), block)),
            (None, Some(node)) => {
                let at = node.range().start;
                edits.push((at..at, format!("{block}{newline}{indent}")));
            }
            (None, None) => {
                let at = text.rfind("</Solution>").unwrap_or(text.len());
                edits.push((at..at, format!("{indent}{block}{newline}")));
            }
        }
    }

    let pairs = configs.pairs();
    for node in project_nodes(&document) {
        let Some(path) = node.attribute("Path") else { continue };
        let file = project_path(root, path);
        let indent = indent_at(text, node.range().start).to_owned();
        let inner = format!("{indent}  ");
        let mut children: Vec<String> = node
            .children()
            .filter(Node::is_element)
            .filter(|child| !RULES.iter().any(|tag| child.has_tag_name(*tag)))
            .map(|child| text[child.range()].to_owned())
            .collect();
        let had_rules =
            node.children().any(|child| RULES.iter().any(|tag| child.has_tag_name(*tag)));
        let mut rules = Vec::new();
        for pair in &pairs {
            let used = configs.project(pair, &file);
            let solution = escape(&format!("{}|{}", pair.configuration, pair.platform));
            if used.config.configuration != pair.configuration {
                let value = escape(&used.config.configuration);
                rules.push(format!("<BuildType Solution=\"{solution}\" Project=\"{value}\" />"));
            }
            if !same_platform(&used.config.platform, &pair.platform) {
                let value = escape(&used.config.platform);
                rules.push(format!("<Platform Solution=\"{solution}\" Project=\"{value}\" />"));
            }
            if !used.build {
                rules.push(format!("<Build Solution=\"{solution}\" Project=\"false\" />"));
            }
        }
        if rules.is_empty() && !had_rules {
            continue;
        }
        children.extend(rules);
        let range = node.range();
        let tag_end =
            text[range.clone()].find('>').map_or(range.end, |index| range.start + index + 1);
        let start_tag = &text[range.start..tag_end];
        let attributes = start_tag
            .trim_start_matches("<Project")
            .trim_end_matches('>')
            .trim_end_matches('/')
            .trim_end();
        let element = match children.is_empty() {
            true => format!("<Project{attributes} />"),
            false => {
                let body: Vec<String> =
                    children.iter().map(|child| format!("{inner}{child}")).collect();
                format!(
                    "<Project{attributes}>{newline}{}{newline}{indent}</Project>",
                    body.join(newline)
                )
            }
        };
        edits.push((range, element));
    }

    let mut out = text.to_owned();
    // From the end, and at one place the element before the insertion in front of it.
    edits.sort_by_key(|(range, _)| std::cmp::Reverse((range.start, range.end)));
    for (range, replacement) in edits {
        out.replace_range(range, &replacement);
    }
    Ok(out)
}
