use serde::Serialize;

use crate::diff::{Change, Report, Severity};

#[derive(Serialize)]
struct Summary {
    breaking: usize,
    compatible: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    doc: Option<usize>,
}

#[derive(Serialize)]
struct JsonReport<'a> {
    old: &'a str,
    new: &'a str,
    summary: Summary,
    changes: Vec<&'a Change>,
}

fn visible(report: &Report, include_docs: bool) -> Vec<&Change> {
    report
        .changes
        .iter()
        .filter(|c| include_docs || c.severity != Severity::Doc)
        .collect()
}

fn summary(report: &Report, include_docs: bool) -> Summary {
    Summary {
        breaking: report.count(Severity::Breaking),
        compatible: report.count(Severity::Compatible),
        doc: include_docs.then(|| report.count(Severity::Doc)),
    }
}

fn summary_line(s: &Summary) -> String {
    let plural = |n: usize, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    let mut line = format!(
        "{}, {}",
        plural(s.breaking, "breaking change"),
        plural(s.compatible, "compatible change")
    );
    if let Some(d) = s.doc {
        line.push_str(&format!(", {}", plural(d, "doc change")));
    }
    line
}

pub fn text(old: &str, new: &str, report: &Report, include_docs: bool) -> String {
    let changes = visible(report, include_docs);
    let mut out = format!("ABI diff: {old} -> {new}\n");
    if changes.is_empty() {
        out.push_str("no ABI changes\n");
        return out;
    }
    for (severity, title) in [
        (Severity::Breaking, "Breaking"),
        (Severity::Compatible, "Compatible"),
        (Severity::Doc, "Docs"),
    ] {
        let group: Vec<_> = changes.iter().filter(|c| c.severity == severity).collect();
        if group.is_empty() {
            continue;
        }
        out.push_str(&format!("\n{title}:\n"));
        for c in group {
            out.push_str(&format!("  - {}\n", c.message));
        }
    }
    out.push_str(&format!(
        "\n{}\n",
        summary_line(&summary(report, include_docs))
    ));
    out
}

pub fn json(old: &str, new: &str, report: &Report, include_docs: bool) -> String {
    let json = JsonReport {
        old,
        new,
        summary: summary(report, include_docs),
        changes: visible(report, include_docs),
    };
    serde_json::to_string_pretty(&json).expect("report serializes") + "\n"
}

pub fn markdown(old: &str, new: &str, report: &Report, include_docs: bool) -> String {
    let changes = visible(report, include_docs);
    let s = summary(report, include_docs);
    let mut out = format!("## ABI diff: `{old}` -> `{new}`\n\n");
    if changes.is_empty() {
        out.push_str("No ABI changes.\n");
        return out;
    }
    out.push_str(&format!("{}\n", summary_line(&s)));
    for (severity, title) in [
        (Severity::Breaking, "Breaking"),
        (Severity::Compatible, "Compatible"),
        (Severity::Doc, "Doc changes"),
    ] {
        let group: Vec<_> = changes.iter().filter(|c| c.severity == severity).collect();
        if group.is_empty() {
            continue;
        }
        out.push_str(&format!("\n### {title}\n\n"));
        for c in group {
            out.push_str(&format!("- {} (`{}`)\n", c.message, c.kind));
        }
    }
    out
}
