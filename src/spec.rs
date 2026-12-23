use std::collections::BTreeMap;
use std::fmt;

use stellar_xdr::{
    Limited, Limits, ReadXdr, ScSpecEntry, ScSpecEventDataFormat, ScSpecEventParamLocationV0,
    ScSpecTypeDef, ScSpecUdtUnionCaseV0, ScSymbol,
};
use wasmparser::{Parser, Payload};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Type {
    Prim(&'static str),
    Option(Box<Type>),
    Result(Box<Type>, Box<Type>),
    Vec(Box<Type>),
    Map(Box<Type>, Box<Type>),
    Tuple(Vec<Type>),
    BytesN(u32),
    Udt(String),
}

impl From<&ScSpecTypeDef> for Type {
    fn from(t: &ScSpecTypeDef) -> Self {
        use ScSpecTypeDef::*;
        match t {
            Val => Type::Prim("Val"),
            Bool => Type::Prim("bool"),
            Void => Type::Prim("void"),
            Error => Type::Prim("Error"),
            U32 => Type::Prim("u32"),
            I32 => Type::Prim("i32"),
            U64 => Type::Prim("u64"),
            I64 => Type::Prim("i64"),
            Timepoint => Type::Prim("Timepoint"),
            Duration => Type::Prim("Duration"),
            U128 => Type::Prim("u128"),
            I128 => Type::Prim("i128"),
            U256 => Type::Prim("u256"),
            I256 => Type::Prim("i256"),
            Bytes => Type::Prim("Bytes"),
            String => Type::Prim("String"),
            Symbol => Type::Prim("Symbol"),
            Address => Type::Prim("Address"),
            MuxedAddress => Type::Prim("MuxedAddress"),
            Option(o) => Type::Option(Box::new(Type::from(&*o.value_type))),
            Result(r) => Type::Result(
                Box::new(Type::from(&*r.ok_type)),
                Box::new(Type::from(&*r.error_type)),
            ),
            Vec(v) => Type::Vec(Box::new(Type::from(&*v.element_type))),
            Map(m) => Type::Map(
                Box::new(Type::from(&*m.key_type)),
                Box::new(Type::from(&*m.value_type)),
            ),
            Tuple(t) => Type::Tuple(t.value_types.iter().map(Type::from).collect()),
            BytesN(b) => Type::BytesN(b.n),
            Udt(u) => Type::Udt(u.name.to_utf8_string_lossy()),
        }
    }
}

fn join(types: &[Type]) -> String {
    types
        .iter()
        .map(Type::to_string)
        .collect::<Vec<_>>()
        .join(", ")
}

impl fmt::Display for Type {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Type::Prim(p) => f.write_str(p),
            Type::Option(t) => write!(f, "Option<{t}>"),
            Type::Result(ok, err) => write!(f, "Result<{ok}, {err}>"),
            Type::Vec(t) => write!(f, "Vec<{t}>"),
            Type::Map(k, v) => write!(f, "Map<{k}, {v}>"),
            Type::Tuple(ts) => write!(f, "({})", join(ts)),
            Type::BytesN(n) => write!(f, "BytesN<{n}>"),
            Type::Udt(name) => f.write_str(name),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Param {
    pub name: String,
    pub ty: Type,
    pub doc: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Function {
    pub doc: String,
    pub inputs: Vec<Param>,
    /// `None` when the function returns nothing.
    pub output: Option<Type>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub name: String,
    pub ty: Type,
    pub doc: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Struct {
    pub doc: String,
    pub fields: Vec<Field>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnionCase {
    pub doc: String,
    /// `None` for void cases.
    pub types: Option<Vec<Type>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Union {
    pub doc: String,
    pub cases: BTreeMap<String, UnionCase>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Variant {
    pub doc: String,
    pub value: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IntEnum {
    pub doc: String,
    pub cases: BTreeMap<String, Variant>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Location {
    Data,
    Topic,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventParam {
    pub name: String,
    pub ty: Type,
    pub location: Location,
    pub doc: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    pub doc: String,
    pub prefix_topics: Vec<String>,
    pub params: Vec<EventParam>,
    pub data_format: &'static str,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Spec {
    pub functions: BTreeMap<String, Function>,
    pub structs: BTreeMap<String, Struct>,
    pub unions: BTreeMap<String, Union>,
    pub enums: BTreeMap<String, IntEnum>,
    pub errors: BTreeMap<String, IntEnum>,
    pub events: BTreeMap<String, Event>,
}

#[derive(Debug)]
pub enum SpecError {
    InvalidWasm(String),
    MissingSpec,
    InvalidSpec(String),
}

impl fmt::Display for SpecError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SpecError::InvalidWasm(e) => write!(f, "not a valid WASM module: {e}"),
            SpecError::MissingSpec => {
                f.write_str("no contractspecv0 section (not a Soroban contract?)")
            }
            SpecError::InvalidSpec(e) => write!(f, "invalid contractspecv0 section: {e}"),
        }
    }
}

impl std::error::Error for SpecError {}

fn symbol(s: &ScSymbol) -> String {
    s.0.to_utf8_string_lossy()
}

fn one_line(msg: &str) -> String {
    msg.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace("[ ", "[")
        .replace(", ]", "]")
}

pub fn parse(wasm: &[u8]) -> Result<Spec, SpecError> {
    let mut sections: Vec<&[u8]> = Vec::new();
    for payload in Parser::new(0).parse_all(wasm) {
        let payload = payload.map_err(|e| SpecError::InvalidWasm(one_line(&e.to_string())))?;
        if let Payload::CustomSection(c) = payload
            && c.name() == "contractspecv0"
        {
            sections.push(c.data());
        }
    }
    if sections.is_empty() {
        return Err(SpecError::MissingSpec);
    }

    let mut spec = Spec::default();
    for data in sections {
        let mut reader = Limited::new(data, Limits::none());
        for entry in ScSpecEntry::read_xdr_iter(&mut reader) {
            let entry = entry.map_err(|e| SpecError::InvalidSpec(e.to_string()))?;
            spec.insert(entry);
        }
    }
    Ok(spec)
}

impl Spec {
    fn insert(&mut self, entry: ScSpecEntry) {
        let doc = |d: &stellar_xdr::StringM<1024>| d.to_utf8_string_lossy();
        match entry {
            ScSpecEntry::FunctionV0(f) => {
                let inputs = f
                    .inputs
                    .iter()
                    .map(|i| Param {
                        name: i.name.to_utf8_string_lossy(),
                        ty: Type::from(&i.type_),
                        doc: doc(&i.doc),
                    })
                    .collect();
                self.functions.insert(
                    symbol(&f.name),
                    Function {
                        doc: doc(&f.doc),
                        inputs,
                        output: f.outputs.first().map(Type::from),
                    },
                );
            }
            ScSpecEntry::UdtStructV0(s) => {
                let fields = s
                    .fields
                    .iter()
                    .map(|f| Field {
                        name: f.name.to_utf8_string_lossy(),
                        ty: Type::from(&f.type_),
                        doc: doc(&f.doc),
                    })
                    .collect();
                self.structs.insert(
                    s.name.to_utf8_string_lossy(),
                    Struct {
                        doc: doc(&s.doc),
                        fields,
                    },
                );
            }
            ScSpecEntry::UdtUnionV0(u) => {
                let cases = u
                    .cases
                    .iter()
                    .map(|c| match c {
                        ScSpecUdtUnionCaseV0::VoidV0(v) => (
                            v.name.to_utf8_string_lossy(),
                            UnionCase {
                                doc: doc(&v.doc),
                                types: None,
                            },
                        ),
                        ScSpecUdtUnionCaseV0::TupleV0(t) => (
                            t.name.to_utf8_string_lossy(),
                            UnionCase {
                                doc: doc(&t.doc),
                                types: Some(t.type_.iter().map(Type::from).collect()),
                            },
                        ),
                    })
                    .collect();
                self.unions.insert(
                    u.name.to_utf8_string_lossy(),
                    Union {
                        doc: doc(&u.doc),
                        cases,
                    },
                );
            }
            ScSpecEntry::UdtEnumV0(e) => {
                let cases = e
                    .cases
                    .iter()
                    .map(|c| {
                        (
                            c.name.to_utf8_string_lossy(),
                            Variant {
                                doc: doc(&c.doc),
                                value: c.value,
                            },
                        )
                    })
                    .collect();
                self.enums.insert(
                    e.name.to_utf8_string_lossy(),
                    IntEnum {
                        doc: doc(&e.doc),
                        cases,
                    },
                );
            }
            ScSpecEntry::UdtErrorEnumV0(e) => {
                let cases = e
                    .cases
                    .iter()
                    .map(|c| {
                        (
                            c.name.to_utf8_string_lossy(),
                            Variant {
                                doc: doc(&c.doc),
                                value: c.value,
                            },
                        )
                    })
                    .collect();
                self.errors.insert(
                    e.name.to_utf8_string_lossy(),
                    IntEnum {
                        doc: doc(&e.doc),
                        cases,
                    },
                );
            }
            ScSpecEntry::EventV0(e) => {
                let params = e
                    .params
                    .iter()
                    .map(|p| EventParam {
                        name: p.name.to_utf8_string_lossy(),
                        ty: Type::from(&p.type_),
                        location: match p.location {
                            ScSpecEventParamLocationV0::Data => Location::Data,
                            ScSpecEventParamLocationV0::TopicList => Location::Topic,
                        },
                        doc: doc(&p.doc),
                    })
                    .collect();
                self.events.insert(
                    e.name.to_utf8_string_lossy(),
                    Event {
                        doc: doc(&e.doc),
                        prefix_topics: e.prefix_topics.iter().map(symbol).collect(),
                        params,
                        data_format: match e.data_format {
                            ScSpecEventDataFormat::SingleValue => "single-value",
                            ScSpecEventDataFormat::Vec => "vec",
                            ScSpecEventDataFormat::Map => "map",
                        },
                    },
                );
            }
        }
    }
}
