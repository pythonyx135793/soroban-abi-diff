use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use serde::Serialize;

use crate::spec::{
    Event, Field, Function, IntEnum, Location, Spec, Struct, Type, Union, UnionCase,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Severity {
    Breaking,
    Compatible,
    Doc,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Change {
    pub severity: Severity,
    /// Stable identifier such as `function_removed`.
    pub kind: &'static str,
    /// The affected item, e.g. `transfer` or a type name.
    pub item: String,
    pub message: String,
}

#[derive(Debug, Default)]
pub struct Report {
    pub changes: Vec<Change>,
}

impl Report {
    pub fn count(&self, severity: Severity) -> usize {
        self.changes
            .iter()
            .filter(|c| c.severity == severity)
            .count()
    }

    pub fn has_breaking(&self) -> bool {
        self.count(Severity::Breaking) > 0
    }

    fn push(&mut self, severity: Severity, kind: &'static str, item: &str, message: String) {
        self.changes.push(Change {
            severity,
            kind,
            item: item.to_string(),
            message,
        });
    }

    fn breaking(&mut self, kind: &'static str, item: &str, message: String) {
        self.push(Severity::Breaking, kind, item, message);
    }

    fn compatible(&mut self, kind: &'static str, item: &str, message: String) {
        self.push(Severity::Compatible, kind, item, message);
    }

    fn doc(&mut self, item: &str, what: &str) {
        self.push(
            Severity::Doc,
            "doc_changed",
            item,
            format!("{what} doc changed"),
        );
    }
}

pub fn diff(old: &Spec, new: &Spec) -> Report {
    let mut r = Report::default();
    diff_functions(&mut r, &old.functions, &new.functions);
    diff_structs(&mut r, &old.structs, &new.structs);
    diff_unions(&mut r, &old.unions, &new.unions);
    diff_int_enums(&mut r, EnumKind::Enum, &old.enums, &new.enums);
    diff_int_enums(&mut r, EnumKind::Error, &old.errors, &new.errors);
    diff_events(&mut r, &old.events, &new.events);
    r
}

/// Names only in `old`, only in `new`, and in both, in sorted order.
fn keys<'a, V>(
    old: &'a BTreeMap<String, V>,
    new: &'a BTreeMap<String, V>,
) -> (Vec<&'a String>, Vec<&'a String>, Vec<&'a String>) {
    let all: BTreeSet<&String> = old.keys().chain(new.keys()).collect();
    let (mut removed, mut added, mut both) = (Vec::new(), Vec::new(), Vec::new());
    for k in all {
        match (old.contains_key(k), new.contains_key(k)) {
            (true, false) => removed.push(k),
            (false, true) => added.push(k),
            _ => both.push(k),
        }
    }
    (removed, added, both)
}

fn ret(t: &Option<Type>) -> String {
    t.as_ref().map_or_else(|| "()".to_string(), Type::to_string)
}

fn join<T: fmt::Display>(items: impl IntoIterator<Item = T>) -> String {
    items
        .into_iter()
        .map(|i| i.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

fn signature(name: &str, f: &Function) -> String {
    let inputs = join(f.inputs.iter().map(|p| format!("{}: {}", p.name, p.ty)));
    format!("{name}({inputs}) -> {}", ret(&f.output))
}

fn diff_functions(
    r: &mut Report,
    old: &BTreeMap<String, Function>,
    new: &BTreeMap<String, Function>,
) {
    let (removed, added, both) = keys(old, new);
    for n in removed {
        r.breaking(
            "function_removed",
            n,
            format!("function {} removed", signature(n, &old[n])),
        );
    }
    for n in added {
        r.compatible(
            "function_added",
            n,
            format!("function {} added", signature(n, &new[n])),
        );
    }
    for n in both {
        let (o, w) = (&old[n], &new[n]);
        if o.inputs.len() != w.inputs.len() {
            r.breaking(
                "function_arity_changed",
                n,
                format!(
                    "function `{n}` parameter count changed from {} to {}",
                    o.inputs.len(),
                    w.inputs.len()
                ),
            );
        }
        for (i, (a, b)) in o.inputs.iter().zip(&w.inputs).enumerate() {
            if a.ty != b.ty {
                r.breaking(
                    "function_param_type_changed",
                    n,
                    format!(
                        "function `{n}` parameter {i} (`{}`) type changed from {} to {}",
                        a.name, a.ty, b.ty
                    ),
                );
            } else if a.name != b.name {
                r.compatible(
                    "function_param_renamed",
                    n,
                    format!(
                        "function `{n}` parameter {i} renamed from `{}` to `{}`",
                        a.name, b.name
                    ),
                );
            }
            if a.doc != b.doc {
                r.doc(n, &format!("function `{n}` parameter `{}`", b.name));
            }
        }
        if o.output != w.output {
            r.breaking(
                "function_return_changed",
                n,
                format!(
                    "function `{n}` return type changed from {} to {}",
                    ret(&o.output),
                    ret(&w.output)
                ),
            );
        }
        if o.doc != w.doc {
            r.doc(n, &format!("function `{n}`"));
        }
    }
}

fn is_tuple_struct(fields: &[Field]) -> bool {
    !fields.is_empty()
        && fields
            .iter()
            .enumerate()
            .all(|(i, f)| f.name == i.to_string())
}

fn diff_structs(r: &mut Report, old: &BTreeMap<String, Struct>, new: &BTreeMap<String, Struct>) {
    let (removed, added, both) = keys(old, new);
    for n in removed {
        r.breaking("struct_removed", n, format!("struct `{n}` removed"));
    }
    for n in added {
        r.compatible("struct_added", n, format!("struct `{n}` added"));
    }
    for n in both {
        let (o, w) = (&old[n], &new[n]);
        let item = format!("struct `{n}`");
        if is_tuple_struct(&o.fields) || is_tuple_struct(&w.fields) {
            diff_positional_fields(r, n, &o.fields, &w.fields);
        } else {
            let shared: Vec<&str> = o
                .fields
                .iter()
                .filter(|f| w.fields.iter().any(|x| x.name == f.name))
                .map(|f| f.name.as_str())
                .collect();
            for f in o
                .fields
                .iter()
                .filter(|f| !shared.contains(&f.name.as_str()))
            {
                r.breaking(
                    "struct_field_removed",
                    n,
                    format!("{item} field `{}` removed", f.name),
                );
            }
            for f in w
                .fields
                .iter()
                .filter(|f| !shared.contains(&f.name.as_str()))
            {
                r.breaking(
                    "struct_field_added",
                    n,
                    format!("{item} field `{}` added", f.name),
                );
            }
            for name in &shared {
                let a = o.fields.iter().find(|x| x.name == *name).unwrap();
                let b = w.fields.iter().find(|x| x.name == *name).unwrap();
                if a.ty != b.ty {
                    r.breaking(
                        "struct_field_type_changed",
                        n,
                        format!(
                            "{item} field `{name}` type changed from {} to {}",
                            a.ty, b.ty
                        ),
                    );
                }
                if a.doc != b.doc {
                    r.doc(n, &format!("{item} field `{name}`"));
                }
            }
            let new_order: Vec<&str> = w
                .fields
                .iter()
                .filter(|f| shared.contains(&f.name.as_str()))
                .map(|f| f.name.as_str())
                .collect();
            if shared != new_order {
                r.breaking(
                    "struct_field_order_changed",
                    n,
                    format!(
                        "{item} field order changed from ({}) to ({})",
                        shared.join(", "),
                        new_order.join(", ")
                    ),
                );
            }
        }
        if o.doc != w.doc {
            r.doc(n, &item);
        }
    }
}

/// Tuple struct fields are encoded positionally, so they are compared by index.
fn diff_positional_fields(r: &mut Report, n: &str, old: &[Field], new: &[Field]) {
    let item = format!("struct `{n}`");
    if old.len() != new.len() {
        r.breaking(
            "struct_field_count_changed",
            n,
            format!(
                "{item} field count changed from {} to {}",
                old.len(),
                new.len()
            ),
        );
    }
    for (i, (a, b)) in old.iter().zip(new).enumerate() {
        if a.ty != b.ty {
            r.breaking(
                "struct_field_type_changed",
                n,
                format!("{item} field {i} type changed from {} to {}", a.ty, b.ty),
            );
        } else if a.name != b.name {
            r.breaking(
                "struct_field_renamed",
                n,
                format!("{item} field {i} renamed from `{}` to `{}`", a.name, b.name),
            );
        }
        if a.doc != b.doc {
            r.doc(n, &format!("{item} field {i}"));
        }
    }
}

fn union_case(name: &str, c: &UnionCase) -> String {
    match &c.types {
        None => name.to_string(),
        Some(ts) => format!("{name}({})", join(ts)),
    }
}

fn diff_unions(r: &mut Report, old: &BTreeMap<String, Union>, new: &BTreeMap<String, Union>) {
    let (removed, added, both) = keys(old, new);
    for n in removed {
        r.breaking("union_removed", n, format!("union `{n}` removed"));
    }
    for n in added {
        r.compatible("union_added", n, format!("union `{n}` added"));
    }
    for n in both {
        let (o, w) = (&old[n], &new[n]);
        let (cr, ca, cb) = keys(&o.cases, &w.cases);
        for c in cr {
            r.breaking(
                "union_case_removed",
                n,
                format!("union `{n}` case `{}` removed", union_case(c, &o.cases[c])),
            );
        }
        for c in ca {
            r.compatible(
                "union_case_added",
                n,
                format!("union `{n}` case `{}` added", union_case(c, &w.cases[c])),
            );
        }
        for c in cb {
            let (a, b) = (&o.cases[c], &w.cases[c]);
            if a.types != b.types {
                r.breaking(
                    "union_case_changed",
                    n,
                    format!(
                        "union `{n}` case changed from `{}` to `{}`",
                        union_case(c, a),
                        union_case(c, b)
                    ),
                );
            }
            if a.doc != b.doc {
                r.doc(n, &format!("union `{n}` case `{c}`"));
            }
        }
        if o.doc != w.doc {
            r.doc(n, &format!("union `{n}`"));
        }
    }
}

#[derive(Clone, Copy)]
enum EnumKind {
    Enum,
    Error,
}

impl EnumKind {
    fn label(self) -> &'static str {
        match self {
            EnumKind::Enum => "enum",
            EnumKind::Error => "error enum",
        }
    }

    fn kinds(self) -> [&'static str; 5] {
        match self {
            EnumKind::Enum => [
                "enum_removed",
                "enum_added",
                "enum_case_removed",
                "enum_case_added",
                "enum_value_changed",
            ],
            EnumKind::Error => [
                "error_enum_removed",
                "error_enum_added",
                "error_enum_case_removed",
                "error_enum_case_added",
                "error_enum_value_changed",
            ],
        }
    }
}

fn diff_int_enums(
    r: &mut Report,
    kind: EnumKind,
    old: &BTreeMap<String, IntEnum>,
    new: &BTreeMap<String, IntEnum>,
) {
    let label = kind.label();
    let [k_removed, k_added, k_case_removed, k_case_added, k_value] = kind.kinds();
    let (removed, added, both) = keys(old, new);
    for n in removed {
        r.breaking(k_removed, n, format!("{label} `{n}` removed"));
    }
    for n in added {
        r.compatible(k_added, n, format!("{label} `{n}` added"));
    }
    for n in both {
        let (o, w) = (&old[n], &new[n]);
        let (cr, ca, cb) = keys(&o.cases, &w.cases);
        for c in cr {
            r.breaking(
                k_case_removed,
                n,
                format!("{label} `{n}` case `{c}` ({}) removed", o.cases[c].value),
            );
        }
        for c in ca {
            r.compatible(
                k_case_added,
                n,
                format!("{label} `{n}` case `{c}` ({}) added", w.cases[c].value),
            );
        }
        for c in cb {
            let (a, b) = (&o.cases[c], &w.cases[c]);
            if a.value != b.value {
                r.breaking(
                    k_value,
                    n,
                    format!(
                        "{label} `{n}` case `{c}` value changed from {} to {}",
                        a.value, b.value
                    ),
                );
            }
            if a.doc != b.doc {
                r.doc(n, &format!("{label} `{n}` case `{c}`"));
            }
        }
        if o.doc != w.doc {
            r.doc(n, &format!("{label} `{n}`"));
        }
    }
}

fn location(l: Location) -> &'static str {
    match l {
        Location::Data => "data",
        Location::Topic => "topic",
    }
}

fn event_signature(name: &str, e: &Event) -> String {
    let params = join(
        e.params
            .iter()
            .map(|p| format!("{}: {} ({})", p.name, p.ty, location(p.location))),
    );
    format!("{name}({params})")
}

fn diff_events(r: &mut Report, old: &BTreeMap<String, Event>, new: &BTreeMap<String, Event>) {
    let (removed, added, both) = keys(old, new);
    for n in removed {
        r.breaking(
            "event_removed",
            n,
            format!("event `{}` removed", event_signature(n, &old[n])),
        );
    }
    for n in added {
        r.compatible(
            "event_added",
            n,
            format!("event `{}` added", event_signature(n, &new[n])),
        );
    }
    for n in both {
        let (o, w) = (&old[n], &new[n]);
        if o.prefix_topics != w.prefix_topics {
            r.breaking(
                "event_prefix_topics_changed",
                n,
                format!(
                    "event `{n}` prefix topics changed from ({}) to ({})",
                    o.prefix_topics.join(", "),
                    w.prefix_topics.join(", ")
                ),
            );
        }
        if o.data_format != w.data_format {
            r.breaking(
                "event_data_format_changed",
                n,
                format!(
                    "event `{n}` data format changed from {} to {}",
                    o.data_format, w.data_format
                ),
            );
        }
        if o.params.len() != w.params.len() {
            r.breaking(
                "event_param_count_changed",
                n,
                format!(
                    "event `{n}` parameter count changed from {} to {}",
                    o.params.len(),
                    w.params.len()
                ),
            );
        }
        for (i, (a, b)) in o.params.iter().zip(&w.params).enumerate() {
            if a.ty != b.ty {
                r.breaking(
                    "event_param_type_changed",
                    n,
                    format!(
                        "event `{n}` parameter {i} (`{}`) type changed from {} to {}",
                        a.name, a.ty, b.ty
                    ),
                );
            }
            if a.location != b.location {
                r.breaking(
                    "event_param_location_changed",
                    n,
                    format!(
                        "event `{n}` parameter {i} (`{}`) moved from {} to {}",
                        a.name,
                        location(a.location),
                        location(b.location)
                    ),
                );
            }
            if a.ty == b.ty && a.name != b.name {
                r.compatible(
                    "event_param_renamed",
                    n,
                    format!(
                        "event `{n}` parameter {i} renamed from `{}` to `{}`",
                        a.name, b.name
                    ),
                );
            }
            if a.doc != b.doc {
                r.doc(n, &format!("event `{n}` parameter `{}`", b.name));
            }
        }
        if o.doc != w.doc {
            r.doc(n, &format!("event `{n}`"));
        }
    }
}

impl fmt::Display for Severity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Severity::Breaking => "breaking",
            Severity::Compatible => "compatible",
            Severity::Doc => "doc",
        })
    }
}
