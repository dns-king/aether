use super::*;
use data::{Sample, source};
use std::collections::BTreeSet;

const COLLECTIONS: &str =
    include_str!("../../../../../fixtures/generalization/v1/collections.json");
pub const ROUTES: &str = include_str!("../../../../../fixtures/routing/held-out-v1.json");
pub const CHECKS: &str = include_str!("../../../../../fixtures/verification/v1.json");
pub const MIXED: &str = include_str!("../../../../../fixtures/workloads/selective-v1.json");

pub fn fresh(smoke: bool) -> Result<(Vec<String>, Vec<Sample>)> {
    let fields: Vec<[String; 6]> = serde_json::from_str(COLLECTIONS)?;
    let mut docs = vec![];
    let mut qs = vec![];
    let mut known = BTreeSet::new();
    let mut prior = BTreeSet::new();
    for (i, (_, n)) in data::SETS.into_iter().enumerate() {
        let (texts, rows) = data::generate(i, n)?;
        prior.extend(texts);
        known.extend(rows.into_iter().map(|s| s.query));
    }
    for (i, [domain, item, id, unit, place, role]) in fields
        .into_iter()
        .take(if smoke { 1 } else { 12 })
        .enumerate()
    {
        let start = docs.len();
        let count = 37 + i * 11;
        let day = 3 + 2 * i;
        let tag = format!("{item} ({id})");
        let pad = format!("Retain the receipt for the {domain}. Copy the signed docket. ")
            .repeat(7 + i % 5);
        let mut bundle = [
            format!("Inventory • {domain}\n{tag} | confirmed stock | {count} {unit}"),
            format!("Transfer slip #{day} — {tag} moves to the {place}."),
            format!("Custody of {tag} rests with the {role}."),
            format!("Red notice for {id}: handling class = fragile."),
            format!("Blue notice for {id}: handling class = robust."),
            format!(
                "{id}/OLD superseded worksheet lists {} {unit} for the {item}.",
                count + 1
            ),
            format!("See the inventory for {tag}. Stock review pending."),
            format!("Stock review pending. See inventory for {tag}."),
            format!("{pad}\nRelease of {tag} requires the phrase \"safe passage\".\n{pad}"),
            format!("Ticket {id} was stamped on day {day}."),
        ];
        bundle.rotate_left(i % 10);
        docs.extend(bundle);
        let cases = [
            (
                "stock",
                format!("{tag} — how many {unit} are confirmed in inventory?"),
                vec![0],
            ),
            (
                "transfer",
                format!("From the transfer slip, where should I take {id}?"),
                vec![1],
            ),
            (
                "join",
                format!("I need both the destination and custodian for {tag}."),
                vec![1, 2],
            ),
            (
                "conflict",
                format!("Do the red and blue handling notices agree for {id}?"),
                vec![3, 4],
            ),
            (
                "redundant",
                format!("Ignore pending reviews. Give the confirmed inventory count for {tag}."),
                vec![0],
            ),
            (
                "numeric",
                format!("Disregard {id}/OLD. Which day was ticket {id} stamped?"),
                vec![9],
            ),
            (
                "unsupported",
                format!("Name the insurer covering {tag} during transport."),
                vec![],
            ),
            (
                "structured",
                format!(
                    "Fill JSON fields \"stock\", \"custodian\" and \"stamp_day\" from the {domain} files for {id}."
                ),
                vec![0, 2, 9],
            ),
            (
                "tight",
                format!("For {id}, list the transfer destination and release phrase."),
                vec![1, 8],
            ),
            (
                "long",
                format!("Quote the release phrase embedded in the {tag} receipt instructions."),
                vec![8],
            ),
        ];
        for (family, query, labels) in cases {
            ensure!(known.insert(query.clone()), "overlapping question");
            let required = labels
                .into_iter()
                .map(|j| source(start + (j + 10 - i % 10) % 10))
                .collect();
            qs.push(Sample {
                query,
                required,
                group: id.clone(),
                family: family.into(),
                answer: vec![],
                target: match family {
                    "unsupported" => Target::Unsupported,
                    "conflict" => Target::Conflict,
                    _ => Target::Facts,
                },
                budget: match family {
                    "tight" => 540,
                    "long" => 1872,
                    _ => [720, 1120, 1500][i % 3],
                },
            });
        }
    }
    ensure!(
        docs.iter().all(|d| prior.insert(d.clone())),
        "overlapping document"
    );
    Ok((docs, qs))
}
pub fn tasks() -> Result<Vec<crate::workload::Task>> {
    let mut v: Vec<_> = serde_json::from_str(crate::BASELINE)?;
    v.extend(serde_json::from_str::<Vec<crate::workload::Task>>(MIXED)?);
    Ok(v)
}
pub fn corpus(set: &str) -> Result<(Vec<String>, Vec<Sample>)> {
    match set {
        "test" => data::generate(2, 18),
        "shift" => data::generate(3, 12),
        "fresh" | "smoke" => fresh(set == "smoke"),
        _ => anyhow::bail!("unknown corpus"),
    }
}
pub fn qa() -> Result<Vec<Sample>> {
    let rows = corpus("test")?.1;
    let names = [
        "lookup",
        "identifier",
        "paraphrase",
        "multiple",
        "unsupported",
        "conflict",
    ];
    (0..18)
        .map(|i| {
            rows.iter()
                .filter(|r| r.family == names[i % 6])
                .nth(i)
                .cloned()
                .context("QA sample")
        })
        .collect()
}
