#![allow(dead_code)]

use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

use stellar_xdr::*;

pub fn s<const N: u32>(v: &str) -> StringM<N> {
    v.try_into().unwrap()
}

pub fn sym(v: &str) -> ScSymbol {
    ScSymbol(v.try_into().unwrap())
}

pub fn udt(name: &str) -> ScSpecTypeDef {
    ScSpecTypeDef::Udt(ScSpecTypeUdt { name: s(name) })
}

pub fn vec_of(t: ScSpecTypeDef) -> ScSpecTypeDef {
    ScSpecTypeDef::Vec(Box::new(ScSpecTypeVec {
        element_type: Box::new(t),
    }))
}

#[derive(Clone)]
pub struct Func {
    pub name: &'static str,
    pub doc: &'static str,
    pub inputs: Vec<(&'static str, ScSpecTypeDef)>,
    pub output: Option<ScSpecTypeDef>,
}

pub fn func(
    name: &'static str,
    inputs: Vec<(&'static str, ScSpecTypeDef)>,
    output: Option<ScSpecTypeDef>,
) -> Func {
    Func {
        name,
        doc: "",
        inputs,
        output,
    }
}

impl Func {
    pub fn doc(mut self, doc: &'static str) -> Self {
        self.doc = doc;
        self
    }

    pub fn entry(&self) -> ScSpecEntry {
        ScSpecEntry::FunctionV0(ScSpecFunctionV0 {
            doc: s(self.doc),
            name: sym(self.name),
            inputs: self
                .inputs
                .iter()
                .map(|(n, t)| ScSpecFunctionInputV0 {
                    doc: s(""),
                    name: s(n),
                    type_: t.clone(),
                })
                .collect::<Vec<_>>()
                .try_into()
                .unwrap(),
            outputs: self
                .output
                .clone()
                .into_iter()
                .collect::<Vec<_>>()
                .try_into()
                .unwrap(),
        })
    }
}

pub fn structure(name: &str, doc: &str, fields: &[(&str, ScSpecTypeDef)]) -> ScSpecEntry {
    ScSpecEntry::UdtStructV0(ScSpecUdtStructV0 {
        doc: s(doc),
        lib: s(""),
        name: s(name),
        fields: fields
            .iter()
            .map(|(n, t)| ScSpecUdtStructFieldV0 {
                doc: s(""),
                name: s(n),
                type_: t.clone(),
            })
            .collect::<Vec<_>>()
            .try_into()
            .unwrap(),
    })
}

/// `None` payload makes a void case.
pub fn union(name: &str, cases: &[(&str, Option<Vec<ScSpecTypeDef>>)]) -> ScSpecEntry {
    ScSpecEntry::UdtUnionV0(ScSpecUdtUnionV0 {
        doc: s(""),
        lib: s(""),
        name: s(name),
        cases: cases
            .iter()
            .map(|(n, types)| match types {
                None => ScSpecUdtUnionCaseV0::VoidV0(ScSpecUdtUnionCaseVoidV0 {
                    doc: s(""),
                    name: s(n),
                }),
                Some(ts) => ScSpecUdtUnionCaseV0::TupleV0(ScSpecUdtUnionCaseTupleV0 {
                    doc: s(""),
                    name: s(n),
                    type_: ts.clone().try_into().unwrap(),
                }),
            })
            .collect::<Vec<_>>()
            .try_into()
            .unwrap(),
    })
}

pub fn enumeration(name: &str, cases: &[(&str, u32)]) -> ScSpecEntry {
    ScSpecEntry::UdtEnumV0(ScSpecUdtEnumV0 {
        doc: s(""),
        lib: s(""),
        name: s(name),
        cases: cases
            .iter()
            .map(|(n, v)| ScSpecUdtEnumCaseV0 {
                doc: s(""),
                name: s(n),
                value: *v,
            })
            .collect::<Vec<_>>()
            .try_into()
            .unwrap(),
    })
}

pub fn error_enum(name: &str, cases: &[(&str, u32)]) -> ScSpecEntry {
    ScSpecEntry::UdtErrorEnumV0(ScSpecUdtErrorEnumV0 {
        doc: s(""),
        lib: s(""),
        name: s(name),
        cases: cases
            .iter()
            .map(|(n, v)| ScSpecUdtErrorEnumCaseV0 {
                doc: s(""),
                name: s(n),
                value: *v,
            })
            .collect::<Vec<_>>()
            .try_into()
            .unwrap(),
    })
}

pub fn event(
    name: &str,
    prefix: &[&str],
    params: &[(&str, ScSpecTypeDef, bool)],
    format: ScSpecEventDataFormat,
) -> ScSpecEntry {
    ScSpecEntry::EventV0(ScSpecEventV0 {
        doc: s(""),
        lib: s(""),
        name: s(name),
        prefix_topics: prefix
            .iter()
            .map(|p| sym(p))
            .collect::<Vec<_>>()
            .try_into()
            .unwrap(),
        params: params
            .iter()
            .map(|(n, t, topic)| ScSpecEventParamV0 {
                doc: s(""),
                name: s(n),
                type_: t.clone(),
                location: if *topic {
                    ScSpecEventParamLocationV0::TopicList
                } else {
                    ScSpecEventParamLocationV0::Data
                },
            })
            .collect::<Vec<_>>()
            .try_into()
            .unwrap(),
        data_format: format,
    })
}

fn leb(mut v: usize, out: &mut Vec<u8>) {
    loop {
        let byte = (v & 0x7f) as u8;
        v >>= 7;
        if v == 0 {
            out.push(byte);
            return;
        }
        out.push(byte | 0x80);
    }
}

pub fn custom_section(name: &str, data: &[u8]) -> Vec<u8> {
    let mut body = Vec::new();
    leb(name.len(), &mut body);
    body.extend(name.as_bytes());
    body.extend(data);
    let mut section = vec![0];
    leb(body.len(), &mut section);
    section.extend(body);
    section
}

pub fn spec_bytes(entries: &[ScSpecEntry]) -> Vec<u8> {
    entries
        .iter()
        .flat_map(|e| e.to_xdr(Limits::none()).unwrap())
        .collect()
}

/// A minimal but valid WASM module carrying `entries` in a `contractspecv0` section.
pub fn wasm(entries: &[ScSpecEntry]) -> Vec<u8> {
    let mut m = b"\0asm\x01\0\0\0".to_vec();
    // A `name` custom section first, to prove other custom sections are skipped.
    m.extend(custom_section("name", &[0]));
    m.extend(custom_section("contractspecv0", &spec_bytes(entries)));
    m
}

pub fn funcs(fs: &[Func]) -> Vec<u8> {
    wasm(&fs.iter().map(Func::entry).collect::<Vec<_>>())
}

static COUNTER: AtomicUsize = AtomicUsize::new(0);

pub struct TempFile(pub PathBuf);

impl TempFile {
    pub fn new(bytes: &[u8]) -> Self {
        let n = COUNTER.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("soroban-abi-diff-{}-{n}.wasm", std::process::id()));
        std::fs::write(&path, bytes).unwrap();
        TempFile(path)
    }

    pub fn path(&self) -> &str {
        self.0.to_str().unwrap()
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}
