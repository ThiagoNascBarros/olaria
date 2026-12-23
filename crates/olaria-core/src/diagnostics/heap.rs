//! What is in the memory of a .NET program, by type, from the report of `dotnet-gcdump`.

use std::{collections::HashMap, sync::LazyLock};

use regex::Regex;

/// The objects of one type.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TypeUsage {
    pub name: String,
    pub count: u64,
    pub bytes: u64,
}

/// The memory at some moment, with the types that use the most first.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub objects: u64,
    pub bytes: u64,
    pub types: Vec<TypeUsage>,
}

/// How much a type grew between two snapshots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Growth {
    pub name: String,
    pub count: i64,
    pub bytes: i64,
}

/// Size of each object (an average), how many there are and the type, sometimes followed by a range
/// of sizes and the module.
static ROW: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"^\s*([\d.,\s]*\d)\s\s+([\d.,]+)\s\s?(\S.*?)(?: \(Bytes > \w+\))?(?:\s+\[[^\]]*\])?\s*$",
    )
    .ok()
});

impl Snapshot {
    pub fn parse(report: &str) -> Self {
        let mut snapshot = Self::default();
        let mut types: HashMap<String, TypeUsage> = HashMap::new();
        for line in report.lines() {
            // The numbers have the separators of the language of the system.
            let number = |text: &str| -> Option<u64> {
                text.chars().filter(char::is_ascii_digit).collect::<String>().parse().ok()
            };
            if let Some((total, _)) = line.split_once("GC Heap bytes") {
                snapshot.bytes = number(total).unwrap_or_default();
                continue;
            }
            if let Some((total, _)) = line.split_once("GC Heap objects") {
                snapshot.objects = number(total).unwrap_or_default();
                continue;
            }
            let Some(row) = ROW.as_ref().and_then(|row| row.captures(line)) else { continue };
            let (Some(size), Some(count)) = (number(&row[1]), number(&row[2])) else { continue };
            let usage = types.entry(row[3].to_owned()).or_default();
            usage.count += count;
            usage.bytes += size * count;
        }
        snapshot.types =
            types.into_iter().map(|(name, usage)| TypeUsage { name, ..usage }).collect();
        snapshot.types.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
        snapshot
    }

    /// What changed since `before`, starting by what grew the most.
    pub fn growth_since(&self, before: &Self) -> Vec<Growth> {
        let mut changes: HashMap<&str, (i64, i64)> = HashMap::new();
        let signed = |value: u64| i64::try_from(value).unwrap_or(i64::MAX);
        for (types, sign) in [(&self.types, 1), (&before.types, -1)] {
            for usage in types {
                let (count, bytes) = changes.entry(&usage.name).or_default();
                *count += sign * signed(usage.count);
                *bytes += sign * signed(usage.bytes);
            }
        }
        let changes = changes.into_iter().filter(|(_, change)| *change != (0, 0));
        let mut growth: Vec<_> = changes
            .map(|(name, (count, bytes))| Growth { name: name.to_owned(), count, bytes })
            .collect();
        growth.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
        growth
    }
}

/// A size as people read it: `1,2 MB`.
pub fn readable_size(bytes: u64) -> String {
    let value = bytes as f64;
    let (value, unit) = match bytes {
        0..1_024 => return format!("{bytes} B"),
        1_024..1_048_576 => (value / 1_024., "KB"),
        1_048_576..1_073_741_824 => (value / 1_048_576., "MB"),
        _ => (value / 1_073_741_824., "GB"),
    };
    format!("{value:.1} {unit}").replace('.', ",")
}

/// A whole number with its thousands apart: `10.412`.
pub fn readable_count(count: u64) -> String {
    let digits = count.to_string();
    let mut shown = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            shown.push('.');
        }
        shown.push(digit);
    }
    shown
}

#[cfg(test)]
mod tests {
    use super::*;

    const REPORT: &str = "     33,545,313  GC Heap bytes
          3,201  GC Heap objects

   Object Bytes     Count  Type
        100,024       333  System.Byte[] (Bytes > 100K)  [System.Private.CoreLib.dll]
         16,592         1  System.Byte[] (Bytes > 10K)  [System.Private.CoreLib.dll]
            640         9  System.Reflection.RuntimeMethodInfo[]  [System.Private.CoreLib.dll]
             32         1  Loja.Forno  [L.dll]
             24         2  Entry<System.Int32,System.String>[]
";

    #[test]
    fn reads_the_report() {
        let snapshot = Snapshot::parse(REPORT);
        assert_eq!((snapshot.objects, snapshot.bytes), (3_201, 33_545_313));
        let types: Vec<_> =
            snapshot.types.iter().map(|it| (it.name.as_str(), it.count, it.bytes)).collect();
        assert_eq!(
            types,
            [
                ("System.Byte[]", 334, 333 * 100_024 + 16_592),
                ("System.Reflection.RuntimeMethodInfo[]", 9, 5_760),
                ("Entry<System.Int32,System.String>[]", 2, 48),
                ("Loja.Forno", 1, 32),
            ]
        );
        // The same, in a system in Portuguese.
        assert_eq!(Snapshot::parse(&REPORT.replace(',', ".")).types[0], snapshot.types[0]);
    }

    #[test]
    fn what_grew_the_most_comes_first() {
        let usage = |name: &str, count, bytes| TypeUsage { name: name.into(), count, bytes };
        let before =
            Snapshot { types: vec![usage("A", 5, 50), usage("B", 1, 10)], ..Snapshot::default() };
        let after = Snapshot {
            types: vec![usage("C", 100, 900), usage("A", 6, 60), usage("B", 1, 10)],
            ..Snapshot::default()
        };
        let growth = after.growth_since(&before);
        let growth: Vec<_> =
            growth.iter().map(|it| (it.name.as_str(), it.count, it.bytes)).collect();
        assert_eq!(growth, [("C", 100, 900), ("A", 1, 10)]);
        assert_eq!(before.growth_since(&after)[1].count, -100);
    }

    #[test]
    fn numbers_as_people_read_them() {
        assert_eq!(readable_size(900), "900 B");
        assert_eq!(readable_size(56_000_000), "53,4 MB");
        assert_eq!(readable_count(1_234_567), "1.234.567");
        assert_eq!(readable_count(12), "12");
    }
}
