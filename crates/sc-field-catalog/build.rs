// SPDX-FileCopyrightText: Cloud Imperium Games
//
// SPDX-License-Identifier: LicenseRef-StarCitizen-Developer-Terms

//! Generates `$OUT_DIR/catalog.rs` from `fields.toml`, type-checking every `path` against the `.proto` schema.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde::Deserialize;

const PROTO_FILES: [&str; 2] = [
    "sc/game/telemetry/v1/api.proto",
    "sc/game/telemetry/v1/types.proto",
];

const ROOT_MESSAGE: &str = "TelemetryStreamResponse";

const GAUGE_MESSAGE: &str = "Gauge";
const AVAILABILITY_MESSAGE: &str = "Availability";

// Prints and exits rather than returning `Err`, whose `Debug` output escapes the newlines.
fn main() {
    if let Err(error) = run() {
        eprintln!("\nsc-field-catalog: {error}\n");
        std::process::exit(1);
    }
}

fn run() -> Result<(), String> {
    let manifest_dir = PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR is set by cargo"),
    );
    let out_dir =
        PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR is set by cargo for build scripts"));

    // SDK layout: fields.toml ships in this crate, and the schemas in the sc-telemetry-proto
    // crate next to it, so a git dependency on the SDK builds without any other checkout.
    let fields_path = manifest_dir.join("fields.toml");
    println!("cargo:rerun-if-changed=fields.toml");

    let proto_root = manifest_dir
        .join("../sc-telemetry-proto/proto")
        .canonicalize()
        .expect("sc-telemetry-proto/proto not found; expected it next to crates/sc-field-catalog");

    let mut schema = Schema::default();
    for proto in PROTO_FILES {
        let path = proto_root.join(proto);
        println!("cargo:rerun-if-changed={}", path.display());
        schema.parse_file(&path)?;
    }

    let catalog = std::fs::read_to_string(&fields_path)
        .map_err(|e| format!("cannot read {}: {e}", fields_path.display()))?;
    let catalog: Catalog = toml::from_str(&catalog)
        .map_err(|e| format!("cannot parse {}: {e}", fields_path.display()))?;

    let generated = generate(&catalog, &schema)?;
    let out_file = out_dir.join("catalog.rs");
    std::fs::write(&out_file, generated)
        .map_err(|e| format!("cannot write {}: {e}", out_file.display()))?;

    Ok(())
}

#[derive(Deserialize)]
struct Catalog {
    field: Vec<RawField>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawField {
    id: String,
    path: Option<String>,
    extract: Option<String>,
    label: String,
    long_label: Option<String>,
    unit: Option<String>,
    kind: Kind,
    access: RawAccess,
    precision: Option<u8>,
    transform: Option<RawTransform>,
    deadband: Option<f64>,
    sentinel: Option<RawSentinel>,
    zero_sentinel: Option<String>,
    summarize: Option<RawSummarize>,
    compact: Option<RawCompact>,
    #[serde(default)]
    words: BTreeMap<String, String>,
    #[serde(default)]
    levels: Vec<String>,
    #[serde(default)]
    short: BTreeMap<String, String>,
    #[serde(default)]
    low: RawLimits,
    #[serde(default)]
    high: RawLimits,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
enum Kind {
    Scalar,
    Ratio01,
    Gauge,
    Enum,
    Bool,
    Count,
}

#[derive(Deserialize)]
enum RawAccess {
    ReadOnly,
    Toggle(RawToggle),
    Cycle { forward: String, back: String },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawToggle {
    Action(String),
    Inverted {
        action: String,
        #[serde(default)]
        invert: bool,
    },
}

#[derive(Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawLimits {
    warning: Option<f64>,
    danger: Option<f64>,
    critical: Option<f64>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTransform {
    multiply: f64,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawSentinel {
    abs_ge: Option<f64>,
    #[serde(default)]
    also_non_finite: bool,
    render: String,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawSummarize {
    Rule(SummarizeRule),
    Scale(RawScale),
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
enum SummarizeRule {
    Duration,
    Distance,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawScale {
    threshold: f64,
    divisor: f64,
    suffix: String,
    precision: u8,
}

const KEY_WIDTH: usize = 8;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawCompact {
    precision: Option<u8>,
    summarize_precision: Option<u8>,
    style: Option<String>,
}

#[derive(Clone)]
enum Ty {
    Scalar(&'static str),
    Named(String),
}

struct PField {
    name: String,
    ty: Ty,
    optional: bool,
    repeated: bool,
}

#[derive(Default)]
struct PMessage {
    fields: Vec<PField>,
}

struct PEnum {
    values: Vec<(i32, String)>,
}

#[derive(Default)]
struct Schema {
    messages: BTreeMap<String, PMessage>,
    enums: BTreeMap<String, PEnum>,
}

enum Scope {
    Message(String),
    Enum(String),
    Ignored,
}

impl Schema {
    fn parse_file(&mut self, path: &Path) -> Result<(), String> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        let mut scopes: Vec<Scope> = Vec::new();

        for (lineno, raw) in text.lines().enumerate() {
            let line = raw.split("//").next().unwrap_or("").trim();
            if line.is_empty() {
                continue;
            }
            let at = || format!("{}:{}", path.display(), lineno + 1);

            if line == "}" || line == "};" {
                scopes
                    .pop()
                    .ok_or_else(|| format!("unbalanced `}}` at {}", at()))?;
                continue;
            }
            if let Some(name) = block_name(line, "message") {
                self.declare_message(name, &at())?;
                scopes.push(Scope::Message(name.to_string()));
                continue;
            }
            if let Some(name) = block_name(line, "enum") {
                self.declare_enum(name, &at())?;
                scopes.push(Scope::Enum(name.to_string()));
                continue;
            }
            if line.ends_with('{') {
                scopes.push(Scope::Ignored);
                continue;
            }
            if starts_with_word(line, "syntax")
                || starts_with_word(line, "package")
                || starts_with_word(line, "import")
                || starts_with_word(line, "option")
                || starts_with_word(line, "reserved")
                || starts_with_word(line, "rpc")
            {
                continue;
            }

            match scopes.last() {
                Some(Scope::Message(name)) => {
                    let name = name.clone();
                    let field = parse_field(line, &at())?;
                    self.messages
                        .get_mut(&name)
                        .expect("message was declared before its fields")
                        .fields
                        .push(field);
                }
                Some(Scope::Enum(name)) => {
                    let name = name.clone();
                    let value = parse_enum_value(line, &name, &at())?;
                    self.enums
                        .get_mut(&name)
                        .expect("enum was declared before its values")
                        .values
                        .push(value);
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn declare_message(&mut self, name: &str, at: &str) -> Result<(), String> {
        if self.messages.contains_key(name) || self.enums.contains_key(name) {
            return Err(format!("duplicate type name `{name}` at {at}"));
        }
        self.messages.insert(name.to_string(), PMessage::default());
        Ok(())
    }

    fn declare_enum(&mut self, name: &str, at: &str) -> Result<(), String> {
        if self.messages.contains_key(name) || self.enums.contains_key(name) {
            return Err(format!("duplicate type name `{name}` at {at}"));
        }
        self.enums
            .insert(name.to_string(), PEnum { values: Vec::new() });
        Ok(())
    }

    fn message(&self, name: &str) -> Option<&PMessage> {
        self.messages.get(name)
    }
}

fn block_name<'a>(line: &'a str, keyword: &str) -> Option<&'a str> {
    let rest = line.strip_prefix(keyword)?.strip_prefix(' ')?;
    let rest = rest.strip_suffix('{')?.trim();
    (!rest.is_empty() && rest.chars().all(|c| c.is_alphanumeric() || c == '_')).then_some(rest)
}

fn starts_with_word(line: &str, word: &str) -> bool {
    line.strip_prefix(word)
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_whitespace() || c == '(' || c == ';'))
}

fn parse_field(line: &str, at: &str) -> Result<PField, String> {
    let body = line
        .strip_suffix(';')
        .ok_or_else(|| format!("expected `;` at end of field at {at}: `{line}`"))?;
    let mut tokens = body.split_whitespace();

    let mut optional = false;
    let mut repeated = false;
    let mut ty_token = tokens
        .next()
        .ok_or_else(|| format!("empty field declaration at {at}"))?;
    loop {
        match ty_token {
            "optional" => optional = true,
            "repeated" => repeated = true,
            _ => break,
        }
        ty_token = tokens
            .next()
            .ok_or_else(|| format!("field label with no type at {at}: `{line}`"))?;
    }

    let name = tokens
        .next()
        .ok_or_else(|| format!("field with no name at {at}: `{line}`"))?;
    if tokens.next() != Some("=") {
        return Err(format!("expected `= <tag>` at {at}: `{line}`"));
    }

    let simple = ty_token.rsplit('.').next().unwrap_or(ty_token);
    let ty = match scalar_rust_type(simple) {
        Some(rust) => Ty::Scalar(rust),
        None => Ty::Named(simple.to_string()),
    };

    Ok(PField {
        name: name.to_string(),
        ty,
        optional,
        repeated,
    })
}

fn parse_enum_value(line: &str, enum_name: &str, at: &str) -> Result<(i32, String), String> {
    let body = line
        .strip_suffix(';')
        .ok_or_else(|| format!("expected `;` at end of enum value at {at}: `{line}`"))?;
    let (name, ordinal) = body
        .split_once('=')
        .ok_or_else(|| format!("expected `NAME = <ordinal>` at {at}: `{line}`"))?;
    let name = name.trim();
    let ordinal: i32 = ordinal
        .trim()
        .parse()
        .map_err(|e| format!("bad enum ordinal at {at}: `{line}` ({e})"))?;

    let prefix = format!("{}_", screaming_snake(enum_name));
    let short = name.strip_prefix(&prefix).unwrap_or(name);
    Ok((ordinal, short.to_string()))
}

fn scalar_rust_type(proto: &str) -> Option<&'static str> {
    Some(match proto {
        "float" => "f32",
        "double" => "f64",
        "bool" => "bool",
        "int32" | "sint32" | "sfixed32" => "i32",
        "int64" | "sint64" | "sfixed64" => "i64",
        "uint32" | "fixed32" => "u32",
        "uint64" | "fixed64" => "u64",
        "string" => "String",
        "bytes" => "Vec<u8>",
        _ => return None,
    })
}

enum Leaf {
    Scalar { rust: &'static str, optional: bool },
    Enum { type_name: String, optional: bool },
    Gauge,
    Availability,
}

struct ResolvedPath {
    steps: Vec<String>,
    leaf_field: String,
    leaf: Leaf,
}

fn resolve(schema: &Schema, id: &str, path: &str) -> Result<ResolvedPath, String> {
    let segments: Vec<&str> = path.split('.').collect();
    if segments.iter().any(|s| s.is_empty()) {
        return Err(format!("field `{id}`: malformed path `{path}`"));
    }

    let mut current = ROOT_MESSAGE.to_string();
    let mut steps = Vec::new();

    for (i, segment) in segments.iter().enumerate() {
        let message = schema.message(&current).ok_or_else(|| {
            format!("field `{id}`: path `{path}` traverses unknown message `{current}`")
        })?;
        let field = message
            .fields
            .iter()
            .find(|f| f.name == *segment)
            .ok_or_else(|| {
                format!(
                    "field `{id}`: path `{path}` has no field `{segment}` on message `{current}`.\n\
                     `{current}` has: {}",
                    message
                        .fields
                        .iter()
                        .map(|f| f.name.as_str())
                        .collect::<Vec<_>>()
                        .join(", ")
                )
            })?;

        if field.repeated {
            return Err(format!(
                "field `{id}`: path `{path}` addresses repeated field `{current}.{segment}`; \
                 repeated fields need a named `extract`"
            ));
        }

        let is_leaf = i + 1 == segments.len();
        match &field.ty {
            Ty::Scalar(rust) => {
                if !is_leaf {
                    return Err(format!(
                        "field `{id}`: path `{path}` continues past scalar `{current}.{segment}`"
                    ));
                }
                return Ok(ResolvedPath {
                    steps,
                    leaf_field: rust_field_ident(segment),
                    leaf: Leaf::Scalar {
                        rust,
                        optional: field.optional,
                    },
                });
            }
            Ty::Named(name) => {
                if schema.enums.contains_key(name) {
                    if !is_leaf {
                        return Err(format!(
                            "field `{id}`: path `{path}` continues past enum `{current}.{segment}`"
                        ));
                    }
                    return Ok(ResolvedPath {
                        steps,
                        leaf_field: rust_field_ident(segment),
                        leaf: Leaf::Enum {
                            type_name: name.clone(),
                            optional: field.optional,
                        },
                    });
                }
                if !schema.messages.contains_key(name) {
                    return Err(format!(
                        "field `{id}`: path `{path}` references unknown type `{name}` \
                         at `{current}.{segment}`"
                    ));
                }
                if is_leaf {
                    let leaf = match name.as_str() {
                        GAUGE_MESSAGE => Leaf::Gauge,
                        AVAILABILITY_MESSAGE => Leaf::Availability,
                        other => {
                            return Err(format!(
                                "field `{id}`: path `{path}` ends on message `{other}`; only \
                                 `{GAUGE_MESSAGE}` and `{AVAILABILITY_MESSAGE}` render as a value"
                            ))
                        }
                    };
                    return Ok(ResolvedPath {
                        steps,
                        leaf_field: rust_field_ident(segment),
                        leaf,
                    });
                }
                steps.push(rust_field_ident(segment));
                current = name.clone();
            }
        }
    }

    Err(format!("field `{id}`: empty path"))
}

fn rust_field_ident(name: &str) -> String {
    const KEYWORDS: [&str; 51] = [
        "as", "break", "const", "continue", "crate", "dyn", "else", "enum", "extern", "false",
        "fn", "for", "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub",
        "ref", "return", "self", "Self", "static", "struct", "super", "trait", "true", "type",
        "unsafe", "use", "where", "while", "abstract", "become", "box", "do", "final", "macro",
        "override", "priv", "typeof", "unsized", "virtual", "yield", "async", "await", "try",
    ];
    if KEYWORDS.contains(&name) {
        format!("r#{name}")
    } else {
        name.to_string()
    }
}

fn generate(catalog: &Catalog, schema: &Schema) -> Result<String, String> {
    let mut out = String::new();
    out.push_str(
        "// @generated by crates/sc-field-catalog/build.rs from fields.toml — do not edit.\n\
         use crate::{\n    \
             Access, Compact, CompactStyle, EnumState, FieldDef, Kind, Sentinel, Shape, Source,\n    \
             Limits, Summarize, Transform, Value,\n\
         };\n\
         use sc_telemetry_proto::v1::*;\n\n",
    );

    let mut seen_ids: BTreeMap<&str, ()> = BTreeMap::new();
    let mut seen_extractors: BTreeMap<String, &str> = BTreeMap::new();
    let mut enum_tables: BTreeMap<String, String> = BTreeMap::new();
    let mut accessors = String::new();
    let mut defs = String::new();

    for field in &catalog.field {
        if seen_ids.insert(field.id.as_str(), ()).is_some() {
            return Err(format!("duplicate field id `{}`", field.id));
        }

        let mut states: Vec<&str> = Vec::new();
        let (source, accessor, shape) = match (&field.path, &field.extract) {
            (Some(path), None) => {
                let resolved = resolve(schema, &field.id, path)?;
                if let Leaf::Enum { type_name, .. } = &resolved.leaf {
                    states = schema.enums[type_name]
                        .values
                        .iter()
                        .map(|(_, name)| name.as_str())
                        .collect();
                }
                let name = format!("read_{}", field.id);
                let (body, shape) = accessor_body(&resolved, schema, &mut enum_tables)?;
                writeln!(
                    accessors,
                    "/// `{path}`\n\
                     fn {name}(root: &TelemetryStreamResponse) -> Option<Value<'_>> {{\n\
                     {body}\
                     }}\n"
                )
                .expect("writing to a String cannot fail");
                (format!("Source::Path({:?})", path), name, shape)
            }
            (None, Some(extract)) => {
                let name = extractor_fn_name(extract)?;
                if let Some(other) = seen_extractors.insert(name.clone(), &field.id) {
                    return Err(format!(
                        "fields `{other}` and `{}` both map to extractor `{name}`; give one a \
                         distinct extractor name",
                        field.id
                    ));
                }
                let shape = match field.kind {
                    Kind::Bool => "Shape::Bool".to_string(),
                    Kind::Count => "Shape::U32".to_string(),
                    Kind::Enum => "Shape::Str".to_string(),
                    Kind::Gauge => "Shape::Gauge".to_string(),
                    Kind::Scalar | Kind::Ratio01 => "Shape::F32".to_string(),
                };
                (
                    format!("Source::Extract({extract:?})"),
                    format!("crate::extract::{name}"),
                    shape,
                )
            }
            (Some(_), Some(_)) => {
                return Err(format!(
                    "field `{}` has both `path` and `extract`; exactly one is required",
                    field.id
                ))
            }
            (None, None) => {
                return Err(format!(
                    "field `{}` has neither `path` nor `extract`; exactly one is required",
                    field.id
                ))
            }
        };

        check_kind_against_shape(field, &shape)?;
        check_text_rules(field, &states)?;
        writeln!(
            defs,
            "{}",
            field_def_literal(field, &source, &accessor, &shape)
        )
        .expect("writing to a String cannot fail");
    }

    for table in enum_tables.values() {
        out.push_str(table);
    }
    out.push('\n');
    out.push_str(&accessors);
    out.push_str("/// Every selectable field, in `fields.toml` order.\n");
    out.push_str("pub static FIELDS: &[FieldDef] = &[\n");
    out.push_str(&defs);
    out.push_str("];\n");

    Ok(out)
}

fn accessor_body(
    resolved: &ResolvedPath,
    schema: &Schema,
    enum_tables: &mut BTreeMap<String, String>,
) -> Result<(String, String), String> {
    let mut body = String::from("    let v = root;\n");
    for step in &resolved.steps {
        writeln!(body, "    let v = v.{step}.as_ref()?;").expect("writing to a String cannot fail");
    }

    let leaf = &resolved.leaf_field;
    let (expr, shape) = match &resolved.leaf {
        Leaf::Scalar { rust, optional } => {
            let read = if *optional {
                format!("v.{leaf}?")
            } else {
                format!("v.{leaf}")
            };
            match *rust {
                "f32" => (format!("Value::F32({read})"), "Shape::F32".to_string()),
                // A display needs no more than f32's seven digits, even of an interplanetary distance.
                "f64" => (
                    format!("Value::F32({read} as f32)"),
                    "Shape::F32".to_string(),
                ),
                "bool" => (format!("Value::Bool({read})"), "Shape::Bool".to_string()),
                "i32" => (format!("Value::I32({read})"), "Shape::I32".to_string()),
                "i64" => (format!("Value::I64({read})"), "Shape::I64".to_string()),
                "u32" => (format!("Value::U32({read})"), "Shape::U32".to_string()),
                "String" if *optional => (
                    format!("Value::Str(v.{leaf}.as_deref()?)"),
                    "Shape::Str".to_string(),
                ),
                "String" => (
                    format!("Value::Str(v.{leaf}.as_str())"),
                    "Shape::Str".to_string(),
                ),
                other => {
                    return Err(format!(
                        "no Value variant for leaf type `{other}` (field `{leaf}`)"
                    ))
                }
            }
        }
        Leaf::Enum {
            type_name,
            optional,
        } => {
            let table = enum_table_ident(type_name);
            enum_tables
                .entry(table.clone())
                .or_insert_with(|| enum_table(schema, type_name, &table));
            let read = if *optional {
                format!("v.{leaf}?")
            } else {
                format!("v.{leaf}")
            };
            (
                format!("Value::enum_at({table}, {read})"),
                format!("Shape::Enum({table})"),
            )
        }
        Leaf::Gauge => (
            format!(
                "{{\n        let g = v.{leaf}.as_ref()?;\n        \
                 Value::Gauge {{ current: g.current, max: g.max }}\n    }}"
            ),
            "Shape::Gauge".to_string(),
        ),
        Leaf::Availability => (
            format!(
                "{{\n        let a = v.{leaf}.as_ref()?;\n        \
                 Value::Availability {{ enabled: a.enabled, active: a.active }}\n    }}"
            ),
            "Shape::Availability".to_string(),
        ),
    };

    writeln!(body, "    Some({expr})").expect("writing to a String cannot fail");
    Ok((body, shape))
}

fn enum_table_ident(type_name: &str) -> String {
    format!("STATES_{}", screaming_snake(type_name))
}

fn enum_table(schema: &Schema, type_name: &str, ident: &str) -> String {
    let values = schema
        .enums
        .get(type_name)
        .map(|e| e.values.as_slice())
        .unwrap_or_default();
    let mut out = format!("static {ident}: &[EnumState] = &[\n");
    for (ordinal, name) in values {
        writeln!(
            out,
            "    EnumState {{ ordinal: {ordinal}, name: {name:?} }},"
        )
        .expect("writing to a String cannot fail");
    }
    out.push_str("];\n");
    out
}

fn extractor_fn_name(extract: &str) -> Result<String, String> {
    let (head, args) = match extract.split_once('(') {
        Some((head, rest)) => {
            let args = rest
                .strip_suffix(')')
                .ok_or_else(|| format!("unbalanced `(` in extract `{extract}`"))?;
            (head.trim(), args)
        }
        None => (extract.trim(), ""),
    };
    if head.is_empty() || !head.chars().all(|c| c.is_alphanumeric() || c == '_') {
        return Err(format!("malformed extract `{extract}`"));
    }

    let mut name = snake_case(head);
    for arg in args.split(',') {
        let arg = arg.trim();
        if arg.is_empty() || arg.contains('.') {
            continue;
        }
        name.push('_');
        name.push_str(&arg.to_ascii_lowercase());
    }
    Ok(name)
}

fn check_kind_against_shape(field: &RawField, shape: &str) -> Result<(), String> {
    let base = shape.split('(').next().unwrap_or(shape);
    let ok = match field.kind {
        Kind::Bool => base == "Shape::Bool",
        Kind::Gauge => base == "Shape::Gauge",
        Kind::Scalar | Kind::Ratio01 => base == "Shape::F32",
        Kind::Count => matches!(base, "Shape::I32" | "Shape::I64" | "Shape::U32"),
        Kind::Enum => matches!(base, "Shape::Enum" | "Shape::Str" | "Shape::Availability"),
    };
    if ok {
        Ok(())
    } else {
        Err(format!(
            "field `{}`: kind `{}` does not match the resolved shape `{base}`",
            field.id,
            field.kind.rust_variant()
        ))
    }
}

fn word_pairs(field: &RawField) -> Vec<(String, &str)> {
    field
        .words
        .iter()
        .map(|(from, to)| {
            let from = if field.kind == Kind::Bool {
                from.to_ascii_uppercase()
            } else {
                from.clone()
            };
            (from, to.as_str())
        })
        .collect()
}

fn check_text_rules(field: &RawField, states: &[&str]) -> Result<(), String> {
    let id = &field.id;
    for from in field.words.keys() {
        let known = match field.kind {
            Kind::Bool => from == "on" || from == "off",
            Kind::Enum => states.contains(&from.as_str()),
            _ => false,
        };
        if !known {
            return Err(format!(
                "field `{id}`: `words` key `{from}` is not `on`/`off` of a bool nor a state of \
                 its proto enum"
            ));
        }
    }
    if !field.levels.is_empty() && !matches!(field.kind, Kind::Count | Kind::Scalar) {
        return Err(format!("field `{id}`: `levels` needs kind Count or Scalar"));
    }
    if let Some(RawSummarize::Rule(_)) = field.summarize {
        if field.kind != Kind::Scalar || field.compact.is_some() || !field.levels.is_empty() {
            return Err(format!(
                "field `{id}`: `summarize = \"duration\"|\"distance\"` needs kind Scalar, with no \
                 `compact` and no `levels`"
            ));
        }
    }

    let mut shown: Vec<String> = word_pairs(field)
        .into_iter()
        .map(|(_, to)| to.to_string())
        .collect();
    shown.extend(field.levels.iter().cloned());
    for word in &shown {
        if word.chars().count() > KEY_WIDTH && !field.short.contains_key(word) {
            return Err(format!(
                "field `{id}`: `{word}` is wider than a key; give it a `short` form"
            ));
        }
    }
    shown.extend(states.iter().map(|state| state.replace('_', " ")));
    for (from, to) in &field.short {
        if !shown.contains(from) {
            return Err(format!(
                "field `{id}`: `short` key `{from}` is not a word this field renders"
            ));
        }
        if to.chars().count() > KEY_WIDTH {
            return Err(format!(
                "field `{id}`: short form `{to}` is wider than a key ({KEY_WIDTH} characters)"
            ));
        }
    }
    Ok(())
}

fn pairs_literal<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let items: Vec<String> = pairs
        .into_iter()
        .map(|(from, to)| format!("({from:?}, {to:?})"))
        .collect();
    format!("&[{}]", items.join(", "))
}

impl Kind {
    fn rust_variant(self) -> &'static str {
        match self {
            Kind::Scalar => "Scalar",
            Kind::Ratio01 => "Ratio01",
            Kind::Gauge => "Gauge",
            Kind::Enum => "Enum",
            Kind::Bool => "Bool",
            Kind::Count => "Count",
        }
    }
}

fn field_def_literal(field: &RawField, source: &str, accessor: &str, shape: &str) -> String {
    let mut out = String::new();
    writeln!(out, "    FieldDef {{").expect("writing to a String cannot fail");
    writeln!(out, "        id: {:?},", field.id).expect("writing to a String cannot fail");
    writeln!(out, "        source: {source},").expect("writing to a String cannot fail");
    writeln!(out, "        label: {:?},", field.label).expect("writing to a String cannot fail");
    writeln!(out, "        long_label: {},", opt_str(&field.long_label))
        .expect("writing to a String cannot fail");
    writeln!(out, "        unit: {},", opt_str(&field.unit))
        .expect("writing to a String cannot fail");
    writeln!(out, "        kind: Kind::{},", field.kind.rust_variant())
        .expect("writing to a String cannot fail");
    writeln!(out, "        access: {},", access_literal(&field.access))
        .expect("writing to a String cannot fail");
    writeln!(out, "        shape: {shape},").expect("writing to a String cannot fail");
    writeln!(out, "        precision: {},", opt_lit(field.precision))
        .expect("writing to a String cannot fail");
    writeln!(
        out,
        "        transform: {},",
        match &field.transform {
            Some(t) => format!("Some(Transform {{ multiply: {:?} }})", t.multiply),
            None => "None".to_string(),
        }
    )
    .expect("writing to a String cannot fail");
    writeln!(out, "        deadband: {},", opt_lit(field.deadband))
        .expect("writing to a String cannot fail");
    writeln!(
        out,
        "        sentinel: {},",
        match &field.sentinel {
            Some(s) => format!(
                "Some(Sentinel {{ abs_ge: {}, also_non_finite: {}, render: {:?} }})",
                opt_lit(s.abs_ge),
                s.also_non_finite,
                s.render
            ),
            None => "None".to_string(),
        }
    )
    .expect("writing to a String cannot fail");
    writeln!(
        out,
        "        zero_sentinel: {},",
        opt_str(&field.zero_sentinel)
    )
    .expect("writing to a String cannot fail");
    writeln!(
        out,
        "        summarize: {},",
        match &field.summarize {
            Some(RawSummarize::Scale(s)) => format!(
                "Some(Summarize::Scale {{ threshold: {:?}, divisor: {:?}, suffix: {:?}, precision: {} }})",
                s.threshold, s.divisor, s.suffix, s.precision
            ),
            Some(RawSummarize::Rule(SummarizeRule::Duration)) =>
                "Some(Summarize::Duration)".to_string(),
            Some(RawSummarize::Rule(SummarizeRule::Distance)) =>
                "Some(Summarize::Distance)".to_string(),
            None => "None".to_string(),
        }
    )
    .expect("writing to a String cannot fail");
    let words = word_pairs(field);
    writeln!(
        out,
        "        words: {},",
        pairs_literal(words.iter().map(|(from, to)| (from.as_str(), *to)))
    )
    .expect("writing to a String cannot fail");
    writeln!(out, "        levels: &{:?},", field.levels).expect("writing to a String cannot fail");
    writeln!(
        out,
        "        short: {},",
        pairs_literal(
            field
                .short
                .iter()
                .map(|(from, to)| (from.as_str(), to.as_str()))
        )
    )
    .expect("writing to a String cannot fail");
    writeln!(
        out,
        "        compact: {},",
        match &field.compact {
            Some(c) => format!(
                "Some(Compact {{ precision: {}, summarize_precision: {}, style: {} }})",
                opt_lit(c.precision),
                opt_lit(c.summarize_precision),
                compact_style_literal(c.style.as_deref())
            ),
            None => "None".to_string(),
        }
    )
    .expect("writing to a String cannot fail");
    writeln!(out, "        low: {},", limits_literal(&field.low))
        .expect("writing to a String cannot fail");
    writeln!(out, "        high: {},", limits_literal(&field.high))
        .expect("writing to a String cannot fail");
    writeln!(out, "        accessor: {accessor},").expect("writing to a String cannot fail");
    write!(out, "    }},").expect("writing to a String cannot fail");
    out
}

fn access_literal(access: &RawAccess) -> String {
    match access {
        RawAccess::ReadOnly => "Access::ReadOnly".to_string(),
        RawAccess::Toggle(RawToggle::Action(action)) => {
            format!("Access::Toggle {{ action: {action:?}, invert: false }}")
        }
        RawAccess::Toggle(RawToggle::Inverted { action, invert }) => {
            format!("Access::Toggle {{ action: {action:?}, invert: {invert} }}")
        }
        RawAccess::Cycle { forward, back } => {
            format!("Access::Cycle {{ forward: {forward:?}, back: {back:?} }}")
        }
    }
}

fn compact_style_literal(style: Option<&str>) -> String {
    match style {
        None => "None".to_string(),
        Some("SiSuffix") => "Some(CompactStyle::SiSuffix)".to_string(),
        Some(other) => panic!("unknown compact style `{other}`; the only style is `SiSuffix`"),
    }
}

fn opt_str(value: &Option<String>) -> String {
    match value {
        Some(s) => format!("Some({s:?})"),
        None => "None".to_string(),
    }
}

fn limits_literal(limits: &RawLimits) -> String {
    format!(
        "Limits {{ warning: {}, danger: {}, critical: {} }}",
        opt_lit(limits.warning),
        opt_lit(limits.danger),
        opt_lit(limits.critical)
    )
}

fn opt_lit<T: std::fmt::Debug>(value: Option<T>) -> String {
    match value {
        Some(v) => format!("Some({v:?})"),
        None => "None".to_string(),
    }
}

fn screaming_snake(camel: &str) -> String {
    snake_case(camel).to_ascii_uppercase()
}

fn snake_case(camel: &str) -> String {
    let chars: Vec<char> = camel.chars().collect();
    let mut out = String::with_capacity(camel.len() + 4);
    for (i, &c) in chars.iter().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            let prev_lower = chars[i - 1].is_ascii_lowercase() || chars[i - 1].is_ascii_digit();
            let next_lower = chars.get(i + 1).is_some_and(char::is_ascii_lowercase);
            if prev_lower || next_lower {
                out.push('_');
            }
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}
