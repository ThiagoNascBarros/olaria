//! What `dotnet watch` says about a change it could not apply.

use super::msbuild::parse_diagnostic;
use crate::language::problem::Problem;

/// How a saved change ended, as far as the output tells.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Nothing that changes the program.
    Unchanged,
    /// The code does not compile.
    Broken(Vec<Problem>),
    /// The change only takes effect in a new start: `dotnet watch` waits for the answer.
    NeedsRestart(Vec<Problem>),
}

/// The changes `dotnet watch` noticed so far, and how the last one ended, when it did.
pub fn last_change(output: &str) -> (usize, Option<Outcome>) {
    let is_change = |line: &&str| {
        line.contains("dotnet watch")
            && ["File updated:", "File added:", "File deleted:"].iter().any(|it| line.contains(it))
    };
    let changes = output.lines().filter(is_change).count();
    let after = output.lines().rev().take_while(|line| !is_change(line)).collect::<Vec<_>>();
    if changes == 0 {
        return (0, None);
    }
    let says = |text: &str| after.iter().any(|line| line.contains(text));
    let problems = || after.iter().rev().filter_map(|line| problem(line)).collect();
    let outcome = match () {
        () if says("Do you want to restart your app") => Some(Outcome::NeedsRestart(problems())),
        () if says("Unable to apply changes due to compilation errors") => {
            Some(Outcome::Broken(problems()))
        }
        // The second one is from the SDK 10.0.300 on.
        () if says("No C# changes to apply") || says("No managed code changes to apply") => {
            Some(Outcome::Unchanged)
        }
        () => None,
    };
    (changes, outcome)
}

fn problem(line: &str) -> Option<Problem> {
    let line = line
        .strip_prefix("dotnet watch")
        .map_or(line, |line| line.split_once(':').map_or(line, |(_, line)| line));
    let line = line.trim();
    // Newer SDKs say the project first: `[Loja (net10.0)] /loja/Program.cs(8,15): error ...`.
    let line = match line.strip_prefix('[').and_then(|line| line.split_once(")] ")) {
        Some((_, line)) => line,
        None => line,
    };
    parse_diagnostic(line)
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: &str = "\
dotnet watch : Hot reload enabled. For a list of supported edits, see https://aka.ms/dotnet/hot-reload.
dotnet watch : Build succeeded: /loja/Loja.csproj
pronto
dotnet watch : File updated: ./Program.cs
";

    #[test]
    fn how_the_last_change_ended() {
        assert_eq!(last_change("pronto\n"), (0, None));
        assert_eq!(last_change(START), (1, None));
        let broken = format!(
            "{START}dotnet watch : Unable to apply changes due to compilation errors.
dotnet watch : /loja/Program.cs(12,21): error CS1525: Invalid expression term '='
velho 3
"
        );
        let (count, outcome) = last_change(&broken);
        let Some(Outcome::Broken(problems)) = outcome else { panic!("{outcome:?}") };
        assert_eq!((count, problems.len(), problems[0].code.as_str()), (1, 1, "CS1525"));

        let rude = format!(
            "{broken}dotnet watch : File updated: ./Program.cs
dotnet watch : Restart is needed to apply the changes.
dotnet watch : /loja/Program.cs(8,15): error ENC0014: Updating the base class of class requires restarting the application.
velho 4
  ? Do you want to restart your app? Yes (y) / No (n) / Always (a) / Never (v)
"
        );
        let (count, outcome) = last_change(&rude);
        let Some(Outcome::NeedsRestart(problems)) = outcome else { panic!("{outcome:?}") };
        assert_eq!((count, problems[0].code.as_str()), (2, "ENC0014"));

        let same = format!(
            "{rude}dotnet watch : File updated: ./Program.cs
dotnet watch : No C# changes to apply.
"
        );
        assert_eq!(last_change(&same), (3, Some(Outcome::Unchanged)));
    }

    #[test]
    fn the_words_of_newer_sdks() {
        let same = format!("{START}dotnet watch : No managed code changes to apply.\n");
        assert_eq!(last_change(&same), (1, Some(Outcome::Unchanged)));

        let rude = format!(
            "{START}dotnet watch : [Loja (net10.0)] /loja/Program.cs(8,15): error ENC0014: Updating it.
  ? Do you want to restart your app? Yes (y) / No (n) / Always (a) / Never (v)
"
        );
        let (_, outcome) = last_change(&rude);
        let Some(Outcome::NeedsRestart(problems)) = outcome else { panic!("{outcome:?}") };
        assert_eq!(problems[0].code, "ENC0014");
        assert!(problems[0].path.ends_with("loja/Program.cs"));
    }
}
