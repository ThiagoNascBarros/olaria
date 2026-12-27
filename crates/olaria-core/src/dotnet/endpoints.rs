//! The HTTP endpoints of the web projects, for "Gerenciador de Pontos de Extremidade" (Visual
//! Studio's Endpoints Explorer): minimal APIs (`app.MapGet("/rota", ...)`, also inside
//! `MapGroup`) and controllers (`[Route]` with `[HttpGet]`...). Read from the source, without
//! building, and turned into requests of the project's `.http` file.

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::LazyLock,
};

use regex::Regex;

use crate::dotnet::{csproj::launch, msbuild::project_traits, solution::Solution};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub project: PathBuf,
    /// `GET`, `POST`...
    pub verb: String,
    /// Always starts with `/`.
    pub route: String,
    pub file: PathBuf,
    /// Line of the declaration, 0-based.
    pub line: usize,
}

impl Endpoint {
    pub fn label(&self) -> String {
        format!("{} {}", self.verb, self.route)
    }
}

static GROUP: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r#"(\w+)\s*=\s*(\w+)\s*\.\s*MapGroup\s*\(\s*@?"([^"]*)""#).ok());
static MAP: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"(\w+)\s*\.\s*Map(Get|Post|Put|Delete|Patch)\s*\(\s*@?"([^"]*)""#).ok()
});
static ROUTE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r#"\[\s*Route\s*\(\s*@?"([^"]*)"\s*\)"#).ok());
static VERB: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r#"\[\s*Http(Get|Post|Put|Delete|Patch)\s*(?:\(\s*@?"([^"]*)"[^)]*\))?\s*\]"#).ok()
});
static CLASS: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\bclass\s+(\w+)").ok());
static METHOD: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"\b(\w+)\s*(?:<[^>]*>)?\s*\(").ok());

/// `/a` + `b/` = `/a/b`, without doubled or missing slashes.
pub fn join_route(prefix: &str, route: &str) -> String {
    if route.starts_with('~') {
        return join_route("", route.trim_start_matches('~'));
    }
    let parts = [prefix, route].into_iter().flat_map(|part| part.split('/'));
    let parts: Vec<_> = parts.filter(|part| !part.is_empty()).collect();
    format!("/{}", parts.join("/"))
}

/// The routes of minimal APIs in a file. A `MapGroup` kept in a variable prefixes the routes
/// mapped on it.
fn minimal_apis(source: &str) -> Vec<(String, String, usize)> {
    let (Some(group), Some(map)) = (GROUP.as_ref(), MAP.as_ref()) else { return Vec::new() };
    let mut prefixes: HashMap<String, String> = HashMap::new();
    let mut found = Vec::new();
    for (line, text) in source.lines().enumerate() {
        for captures in group.captures_iter(text) {
            let parent = prefixes.get(&captures[2]).cloned().unwrap_or_default();
            prefixes.insert(captures[1].to_owned(), join_route(&parent, &captures[3]));
        }
        for captures in map.captures_iter(text) {
            let prefix = prefixes.get(&captures[1]).cloned().unwrap_or_default();
            let verb = captures[2].to_uppercase();
            found.push((verb, join_route(&prefix, &captures[3]), line));
        }
    }
    found
}

/// The actions of controllers in a file: `[Route]` of the class, with `[controller]` and
/// `[action]` replaced, and the route of each `[HttpX]`.
fn controllers(source: &str) -> Vec<(String, String, usize)> {
    let (Some(route), Some(verb), Some(class), Some(method)) =
        (ROUTE.as_ref(), VERB.as_ref(), CLASS.as_ref(), METHOD.as_ref())
    else {
        return Vec::new();
    };
    let mut found = Vec::new();
    let mut pending_route: Option<String> = None;
    let mut controller: Option<(String, String)> = None;
    // Verb and route of an action, until its method name shows.
    let mut pending: Vec<(String, String, usize)> = Vec::new();
    for (line, text) in source.lines().enumerate() {
        let code = text.split("//").next().unwrap_or_default();
        if let Some(captures) = class.captures(code) {
            let name = captures[1].to_owned();
            let is_controller = name.ends_with("Controller");
            controller = is_controller.then(|| {
                let prefix = pending_route.take().unwrap_or_default();
                (name.trim_end_matches("Controller").to_owned(), prefix)
            });
            pending_route = None;
            continue;
        }
        let verbs: Vec<_> = verb.captures_iter(code).collect();
        if !verbs.is_empty() {
            for captures in verbs {
                let route = captures.get(2).map_or("", |it| it.as_str()).to_owned();
                pending.push((captures[1].to_uppercase(), route, line));
            }
        } else if let Some(captures) = route.captures(code) {
            // The class's route, before it, or the action's, among its attributes.
            pending_route = Some(captures[1].to_owned());
            continue;
        }
        let Some((name, prefix)) = &controller else { continue };
        if pending.is_empty() || code.trim_start().starts_with('[') {
            continue;
        }
        let Some(action) = method.captures(code).map(|it| it[1].to_owned()) else { continue };
        let own_route = pending_route.take();
        for (verb, route, at) in pending.drain(..) {
            let route =
                if route.is_empty() { own_route.clone().unwrap_or_default() } else { route };
            let full = join_route(prefix, &route)
                .replace("[controller]", name)
                .replace("[action]", &action);
            found.push((verb, full, at));
        }
    }
    found
}

/// The endpoints of one C# file of `project`.
pub fn find_in_source(source: &str, project: &Path, file: &Path) -> Vec<Endpoint> {
    let mut found = minimal_apis(source);
    found.extend(controllers(source));
    found.sort_by_key(|(_, _, line)| *line);
    found
        .into_iter()
        .map(|(verb, route, line)| Endpoint {
            project: project.to_path_buf(),
            verb,
            route,
            file: file.to_path_buf(),
            line,
        })
        .collect()
}

/// The endpoints of the web projects of the solution.
pub fn discover(solution: &Solution) -> Vec<Endpoint> {
    let projects = solution.projects().into_iter();
    let projects =
        projects.filter(|project| project.exists && project_traits(&project.file).is_web);
    let mut endpoints = Vec::new();
    for project in projects {
        let skip = |name: &std::ffi::OsStr| name == "bin" || name == "obj";
        let files = ignore::WalkBuilder::new(project.dir())
            .filter_entry(move |entry| !skip(entry.file_name()))
            .build()
            .flatten()
            .map(ignore::DirEntry::into_path)
            .filter(|path| path.extension().is_some_and(|extension| extension == "cs"));
        for file in files {
            let Ok(source) = fs::read(&file) else { continue };
            let source = String::from_utf8_lossy(&source);
            endpoints.extend(find_in_source(&source, &project.file, &file));
        }
    }
    endpoints.sort_by(|a, b| (&a.project, &a.route, &a.verb).cmp(&(&b.project, &b.route, &b.verb)));
    endpoints
}

/// The project's `.http` file, as Visual Studio creates it: `<Projeto>.http` beside the project.
pub fn http_file(project: &Path) -> PathBuf {
    let name = project.file_stem().unwrap_or_default().to_string_lossy();
    project.with_file_name(format!("{name}.http"))
}

/// `@Loja_Api_HostAddress`: the variable of the address, with what is not a letter as `_`.
pub fn host_variable(project: &Path) -> String {
    let name = project.file_stem().unwrap_or_default().to_string_lossy();
    let name: String = name.chars().map(|it| if it.is_alphanumeric() { it } else { '_' }).collect();
    format!("{name}_HostAddress")
}

/// The address of the project: the first `http://` of its launch profiles, or the default.
pub fn host_address(project: &Path) -> String {
    let profiles = launch::read_profiles(project).unwrap_or_default();
    let urls = profiles.iter().flat_map(|profile| profile.application_url.split(';'));
    let urls: Vec<_> = urls.map(str::trim).filter(|url| !url.is_empty()).collect();
    let chosen = urls.iter().find(|url| url.starts_with("http://")).or(urls.first());
    chosen.map_or_else(|| "http://localhost:5000".to_owned(), |url| (*url).to_owned())
}

/// "Gerar solicitação": the request of `endpoint` added to the `.http` text, with the address
/// variable first if it is missing. A body is left ready for the verbs that send one.
pub fn add_request(text: &str, endpoint: &Endpoint, address: &str) -> String {
    let variable = host_variable(&endpoint.project);
    let mut out = text.to_owned();
    if !text.lines().any(|line| line.trim_start().starts_with(&format!("@{variable}"))) {
        out = format!("@{variable} = {address}\n\n{out}");
    }
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    if !out.trim().is_empty() && !out.ends_with("\n\n") {
        out.push('\n');
    }
    out.push_str(&format!("{} {{{{{variable}}}}}{}\n", endpoint.verb, endpoint.route));
    match endpoint.verb.as_str() {
        "POST" | "PUT" | "PATCH" => out.push_str("Content-Type: application/json\n\n{\n  \n}\n"),
        _ => out.push_str("Accept: application/json\n"),
    }
    out.push_str("\n###\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn routes(source: &str) -> Vec<String> {
        find_in_source(source, Path::new("/s/Api.csproj"), Path::new("/s/Program.cs"))
            .iter()
            .map(|endpoint| format!("{} {}", endpoint.label(), endpoint.line))
            .collect()
    }

    #[test]
    fn minimal_apis_with_groups() {
        let source = r#"var app = builder.Build();
app.MapGet("/", () => "Olá");
var pedidos = app.MapGroup("/pedidos");
pedidos.MapGet("/{id:int}", (int id) => id);
pedidos.MapPost("", (Pedido p) => p);
var itens = pedidos.MapGroup("itens/");
itens.MapDelete("{item}", () => 1);
app.MapPut("/estoque", () => 1).WithName("x");
"#;
        assert_eq!(
            routes(source),
            [
                "GET / 1",
                "GET /pedidos/{id:int} 3",
                "POST /pedidos 4",
                "DELETE /pedidos/itens/{item} 6",
                "PUT /estoque 7"
            ]
        );
    }

    #[test]
    fn controllers_with_tokens() {
        let source = r#"namespace Loja.Controllers;

[ApiController]
[Route("api/[controller]")]
public class ProdutosController : ControllerBase
{
    [HttpGet]
    public IEnumerable<Produto> Listar() => [];

    [HttpGet("{id}")]
    public Produto Obter(int id) => new();

    [HttpPost]
    [Route("[action]")]
    public IActionResult Criar(Produto produto) => Ok();

    public void Ajuda() { }
}

public class Outra { [HttpGet] public void X() { } }
"#;
        assert_eq!(
            routes(source),
            ["GET /api/Produtos 6", "GET /api/Produtos/{id} 9", "POST /api/Produtos/Criar 12"]
        );
    }

    #[test]
    fn routes_join_without_doubled_slashes() {
        assert_eq!(join_route("/a/", "/b/"), "/a/b");
        assert_eq!(join_route("", ""), "/");
        assert_eq!(join_route("/api", "~/raiz"), "/raiz");
    }

    #[test]
    fn requests_go_to_the_http_file_like_visual_studio() {
        let project = Path::new("/s/Loja.Api/Loja.Api.csproj");
        assert_eq!(http_file(project), Path::new("/s/Loja.Api/Loja.Api.http"));
        let get = Endpoint {
            project: project.into(),
            verb: "GET".into(),
            route: "/pedidos/{id}".into(),
            file: "/s/Program.cs".into(),
            line: 3,
        };
        let text = add_request("", &get, "http://localhost:5080");
        assert_eq!(
            text,
            "@Loja_Api_HostAddress = http://localhost:5080\n\nGET {{Loja_Api_HostAddress}}/pedidos/{id}\nAccept: application/json\n\n###\n"
        );
        let post = Endpoint { verb: "POST".into(), route: "/pedidos".into(), ..get };
        let text = add_request(&text, &post, "http://localhost:5080");
        assert_eq!(text.matches("@Loja_Api_HostAddress =").count(), 1);
        assert!(text.ends_with(
            "###\n\nPOST {{Loja_Api_HostAddress}}/pedidos\nContent-Type: application/json\n\n{\n  \n}\n\n###\n"
        ));
    }
}
