//! A widget type's options, from its `options.json` (options/<type>.json): the
//! file Settings' form and normalizer read too, so both sides apply the same defaults and rules.
//! Parse it once per type (a `LazyLock`), then `read` each instance's `opts`:
//!
//! - bool / string (`max` chars) / number (clamped to `min`..`max`, rounded if `int`) / enum (one
//!   of `values`) / list (`of: "string"` keeps only strings) / any (null: the default): a value of
//!   the wrong type, or outside `values`, gives the field's default.
//! - object: its `fields`, normalized the same way (its default: their defaults).
//!
//! UI-only keys (`hidden`, `step`, `unit`) are ignored here.
use serde_json::{Map, Value};

/// A widget's options.json, parsed once.
pub struct Schema {
    fields: Vec<Field>,
}

struct Field {
    key: String,
    kind: Kind,
    /// Its default, valid for `kind`.
    def: Value,
}

enum Kind {
    Bool,
    /// Max chars.
    Str(Option<usize>),
    Num { min: f64, max: f64, int: bool },
    Enum(Vec<String>),
    /// Only strings kept.
    List(bool),
    Obj(Box<Schema>),
    Any,
}

/// What a getter on a missing key falls back to.
static EMPTY: Schema = Schema { fields: Vec::new() };
static NULL: Value = Value::Null;

impl Schema {
    /// Never panics: a malformed file prints a warning and gives an empty schema (the test
    /// `widget_schemas_parse` catches it before release).
    pub fn parse(json: &str) -> Schema {
        let v = match serde_json::from_str::<Value>(json) {
            Ok(v) => v,
            Err(e) => return bad(&e.to_string()),
        };
        match check_fields(&v, "") {
            Ok(()) => Schema::build(v.as_object()),
            Err(e) => bad(&e),
        }
    }

    /// `opts` normalized over the schema: every schema key present and valid.
    pub fn read(&self, opts: &Value) -> Opts<'_> {
        Opts { s: self, m: self.norm(opts.as_object()) }
    }

    fn build(fields: Option<&Map<String, Value>>) -> Schema {
        Schema { fields: fields.into_iter().flatten().map(|(k, f)| Field::new(k, f)).collect() }
    }

    fn norm(&self, o: Option<&Map<String, Value>>) -> Map<String, Value> {
        self.fields.iter().map(|f| (f.key.clone(), f.norm(o.and_then(|o| o.get(&f.key))))).collect()
    }

    fn field(&self, k: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.key == k)
    }

    /// Field `path`: a key, or keys through objects ("hover.firstDay").
    fn at(&self, path: &str) -> Option<&Field> {
        let mut s: &Schema = self;
        let mut keys = path.split('.').peekable();
        while let Some(k) = keys.next() {
            let f = s.field(k)?;
            if keys.peek().is_none() {
                return Some(f);
            }
            match &f.kind {
                Kind::Obj(sub) => s = sub.as_ref(),
                _ => return None,
            }
        }
        None
    }

    /// The value at index `i` of enum field `path` (the quick editor's choices are indexes).
    pub fn choice(&self, path: &str, i: usize) -> Option<&str> {
        match &self.at(path)?.kind {
            Kind::Enum(vals) => vals.get(i).map(String::as_str),
            _ => None,
        }
    }

    /// `v` as field `path` keeps it (clamped, cut, rounded like `read`). None: there's no such
    /// field, or `v` isn't of its type (an enum: not one of its `values`).
    pub fn fit(&self, path: &str, v: &Value) -> Option<Value> {
        let f = self.at(path)?;
        let ok = match &f.kind {
            Kind::Bool => v.is_boolean(),
            Kind::Str(_) => v.is_string(),
            Kind::Num { .. } => v.as_f64().is_some_and(f64::is_finite),
            Kind::Enum(vals) => v.as_str().is_some_and(|s| vals.iter().any(|x| x.as_str() == s)),
            Kind::List(_) => v.is_array(),
            Kind::Obj(_) => v.is_object(),
            Kind::Any => true,
        };
        ok.then(|| f.norm(Some(v)))
    }
}

fn bad(e: &str) -> Schema {
    eprintln!("widget options.json: {e}");
    Schema { fields: Vec::new() }
}

impl Field {
    /// From a checked field (`check_field`); fallbacks only keep a bad one from panicking.
    fn new(key: &str, f: &Value) -> Field {
        let num = |k: &str| f.get(k).and_then(Value::as_f64);
        let kind = match f.get("type").and_then(Value::as_str).unwrap_or("") {
            "bool" => Kind::Bool,
            "string" => Kind::Str(f.get("max").and_then(Value::as_u64).map(|n| n as usize)),
            "number" => Kind::Num { min: num("min").unwrap_or(f64::MIN), max: num("max").unwrap_or(f64::MAX), int: f.get("int").and_then(Value::as_bool) == Some(true) },
            "enum" => Kind::Enum(f.get("values").and_then(Value::as_array).map(|a| a.iter().filter_map(Value::as_str).map(str::to_owned).collect::<Vec<_>>()).unwrap_or_default()),
            "list" => Kind::List(f.get("of").and_then(Value::as_str) == Some("string")),
            "object" => Kind::Obj(Box::new(Schema::build(f.get("fields").and_then(Value::as_object)))),
            _ => Kind::Any,
        };
        let given = f.get("default");
        let def = match &kind {
            Kind::Bool => Value::Bool(given.and_then(Value::as_bool).unwrap_or(false)),
            Kind::Str(_) => Value::from(given.and_then(Value::as_str).unwrap_or("")),
            Kind::Num { min, .. } => given.filter(|v| v.is_number()).cloned().unwrap_or_else(|| Value::from(*min)),
            // Not one of `values`: the first.
            Kind::Enum(vals) => Value::from(given.and_then(Value::as_str).filter(|d| vals.iter().any(|x| x.as_str() == *d)).or(vals.first().map(String::as_str)).unwrap_or("")),
            Kind::List(_) => given.filter(|v| v.is_array()).cloned().unwrap_or_else(|| Value::Array(Vec::new())),
            Kind::Obj(s) => Value::Object(s.norm(None)),
            Kind::Any => given.cloned().unwrap_or(Value::Null),
        };
        Field { key: key.to_owned(), kind, def }
    }

    /// `v` (the saved value, if any) if valid for this field, else its default.
    fn norm(&self, v: Option<&Value>) -> Value {
        let def = || self.def.clone();
        match &self.kind {
            Kind::Bool => v.filter(|v| v.is_boolean()).cloned().unwrap_or_else(def),
            Kind::Str(max) => v.and_then(Value::as_str).map_or_else(def, |s| Value::String(cut(s, *max))),
            Kind::Num { min, max, int } => v.and_then(Value::as_f64).filter(|n| n.is_finite()).map_or_else(def, |n| {
                let n = n.max(*min).min(*max);
                if *int { Value::from(js_round(n) as i64) } else { Value::from(n) }
            }),
            Kind::Enum(vals) => v.and_then(Value::as_str).filter(|s| vals.iter().any(|x| x.as_str() == *s)).map_or_else(def, Value::from),
            Kind::List(strings) => match v.and_then(Value::as_array) {
                Some(a) if *strings => Value::Array(a.iter().filter(|x| x.is_string()).cloned().collect()),
                Some(a) => Value::Array(a.clone()),
                None => def(),
            },
            Kind::Obj(s) => Value::Object(s.norm(v.and_then(Value::as_object))),
            Kind::Any => v.filter(|v| !v.is_null()).cloned().unwrap_or_else(def),
        }
    }
}

/// `s` cut to `max` chars (Unicode scalar values, as TS's `[...s]`).
fn cut(s: &str, max: Option<usize>) -> String {
    match max.and_then(|m| s.char_indices().nth(m)) {
        Some((i, _)) => s[..i].to_owned(),
        None => s.to_owned(),
    }
}

/// JS's `Math.round`: halves go up (-2.5 → -2), unlike `f64::round`.
fn js_round(n: f64) -> f64 {
    let f = n.floor();
    if n - f >= 0.5 { f + 1.0 } else { f }
}

/// Normalized options; getters never fail (a key not in the schema gives "", false, 0, [], an
/// empty Opts).
pub struct Opts<'s> {
    s: &'s Schema,
    m: Map<String, Value>,
}

impl<'s> Opts<'s> {
    pub fn flag(&self, k: &str) -> bool {
        self.m.get(k).and_then(Value::as_bool).unwrap_or(false)
    }

    pub fn str(&self, k: &str) -> &str {
        self.m.get(k).and_then(Value::as_str).unwrap_or("")
    }

    pub fn num(&self, k: &str) -> f32 {
        self.num64(k) as f32
    }

    pub fn num64(&self, k: &str) -> f64 {
        self.m.get(k).and_then(Value::as_f64).unwrap_or(0.0)
    }

    /// Index of an enum's value in its `values`.
    pub fn pick(&self, k: &str) -> usize {
        match self.s.field(k).map(|f| &f.kind) {
            Some(Kind::Enum(vals)) => {
                let v = self.str(k);
                vals.iter().position(|x| x.as_str() == v).unwrap_or(0)
            }
            _ => 0,
        }
    }

    pub fn list(&self, k: &str) -> &[Value] {
        self.m.get(k).and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[])
    }

    /// A list's strings (others skipped).
    pub fn strings(&self, k: &str) -> Vec<&str> {
        self.list(k).iter().filter_map(Value::as_str).collect()
    }

    /// A nested object's options.
    pub fn obj(&self, k: &str) -> Opts<'s> {
        let s: &'s Schema = self.s;
        match s.field(k).map(|f| &f.kind) {
            Some(Kind::Obj(sub)) => Opts { s: sub, m: self.m.get(k).and_then(Value::as_object).cloned().unwrap_or_default() },
            _ => Opts { s: &EMPTY, m: Map::new() },
        }
    }

    /// The raw normalized value (for `any`).
    pub fn value(&self, k: &str) -> &Value {
        self.m.get(k).unwrap_or(&NULL)
    }

    /// All of them, as an object (comparing two widgets' options by what they mean).
    pub fn to_value(&self) -> Value {
        Value::Object(self.m.clone())
    }
}

/// Strict check of an options.json (the test `widget_schemas_parse`; `parse` warns with it).
#[cfg(test)]
pub(crate) fn check(json: &str) -> Result<(), String> {
    let v: Value = serde_json::from_str(json).map_err(|e| e.to_string())?;
    check_fields(&v, "")
}

/// `v` is an object of valid fields; `at` names it in errors ("" for the file).
fn check_fields(v: &Value, at: &str) -> Result<(), String> {
    let Some(m) = v.as_object() else {
        return Err(format!("{}: not an object", if at.is_empty() { "the file" } else { at }));
    };
    for (k, f) in m {
        let at = if at.is_empty() { k.clone() } else { format!("{at}.{k}") };
        check_field(f, &at)?;
    }
    Ok(())
}

fn check_field(f: &Value, at: &str) -> Result<(), String> {
    let err = |m: &str| -> Result<(), String> { Err(format!("{at}: {m}")) };
    if !f.is_object() {
        return err("not an object");
    }
    let d = f.get("default");
    let ok = match f.get("type").and_then(Value::as_str) {
        Some("bool") => d.is_some_and(Value::is_boolean),
        Some("string") => {
            let max = f.get("max").map(Value::as_u64);
            if max == Some(None) {
                return err("\"max\" is not a whole number");
            }
            let max = max.flatten();
            d.and_then(Value::as_str).is_some_and(|s| max.is_none_or(|m| s.chars().count() as u64 <= m))
        }
        Some("number") => {
            let (Some(lo), Some(hi)) = (f.get("min").and_then(Value::as_f64), f.get("max").and_then(Value::as_f64)) else {
                return err("number without \"min\" and \"max\"");
            };
            if lo > hi {
                return err("\"min\" > \"max\"");
            }
            let int = f.get("int").and_then(Value::as_bool) == Some(true);
            d.and_then(Value::as_f64).is_some_and(|n| n >= lo && n <= hi && (!int || n.fract() == 0.0))
        }
        Some("enum") => {
            let Some(vals) = f.get("values").and_then(Value::as_array).filter(|a| !a.is_empty() && a.iter().all(Value::is_string)) else {
                return err("enum without \"values\" (strings)");
            };
            d.is_some_and(|d| vals.contains(d))
        }
        Some("list") => d.and_then(Value::as_array).is_some_and(|a| f.get("of").and_then(Value::as_str) != Some("string") || a.iter().all(Value::is_string)),
        Some("object") => {
            return match f.get("fields") {
                Some(sub) => check_fields(sub, at),
                None => err("object without \"fields\""),
            };
        }
        Some("any") => d.is_some(),
        Some(t) => return err(format!("unknown type {t:?}").as_str()),
        None => return err("no \"type\""),
    };
    if ok { Ok(()) } else { err("\"default\" missing, of the wrong type, or outside its range / values") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn schema() -> Schema {
        Schema::parse(
            r#"{
                "on": {"type": "bool", "default": true},
                "text": {"type": "string", "default": "hi", "max": 3, "hidden": true},
                "size": {"type": "number", "default": 1, "min": 0.8, "max": 1.5, "step": 0.05},
                "count": {"type": "number", "default": 2, "min": -5, "max": 10, "int": true},
                "format": {"type": "enum", "default": "both", "values": ["time", "both", "date"]},
                "zones": {"type": "list", "default": ["a"], "of": "string"},
                "raw": {"type": "list", "default": []},
                "place": {"type": "any", "default": null},
                "look": {"type": "object", "fields": {
                    "bold": {"type": "bool", "default": false},
                    "font": {"type": "string", "default": "Segoe"}
                }}
            }"#,
        )
    }

    #[test]
    fn choices_and_fits_by_path() {
        let s = schema();
        assert_eq!(s.choice("format", 2), Some("date"));
        assert_eq!(s.choice("format", 3), None);
        assert_eq!(s.choice("on", 0), None);
        assert_eq!(s.fit("size", &json!(9)), Some(json!(1.5)));
        assert_eq!(s.fit("count", &json!(2.6)), Some(json!(3)));
        assert_eq!(s.fit("text", &json!("long")), Some(json!("lon")));
        assert_eq!(s.fit("format", &json!("time")), Some(json!("time")));
        assert_eq!(s.fit("format", &json!("Time")), None);
        assert_eq!(s.fit("on", &json!("yes")), None);
        assert_eq!(s.fit("look.bold", &json!(true)), Some(json!(true)));
        assert_eq!(s.fit("look.size", &json!(1)), None);
        assert_eq!(s.fit("on.x", &json!(true)), None);
        assert_eq!(s.fit("nope", &json!(true)), None);
        let o = s.read(&json!({"on": false}));
        assert_eq!(o.to_value()["on"], json!(false));
        assert_eq!(o.to_value()["format"], json!("both"));
    }

    #[test]
    fn parses_every_kind() {
        assert_eq!(schema().fields.len(), 9);
    }

    #[test]
    fn non_object_input_gives_defaults() {
        let s = schema();
        for input in [json!(null), json!(3), json!("x"), json!([1, 2]), json!({})] {
            let o = s.read(&input);
            assert!(o.flag("on"));
            assert_eq!(o.str("text"), "hi");
            assert_eq!(o.num("size"), 1.0);
            assert_eq!(o.num64("count"), 2.0);
            assert_eq!((o.str("format"), o.pick("format")), ("both", 1));
            assert_eq!(o.strings("zones"), ["a"]);
            assert!(o.list("raw").is_empty());
            assert!(o.value("place").is_null());
            assert!(!o.obj("look").flag("bold"));
            assert_eq!(o.obj("look").str("font"), "Segoe");
        }
    }

    #[test]
    fn wrong_types_give_defaults() {
        let s = schema();
        let o = s.read(&json!({"on": "no", "text": 5, "size": "big", "count": null, "format": 2, "zones": "a", "raw": {}, "look": 7}));
        assert!(o.flag("on"));
        assert_eq!(o.str("text"), "hi");
        assert_eq!(o.num("size"), 1.0);
        assert_eq!(o.num64("count"), 2.0);
        assert_eq!(o.str("format"), "both");
        assert_eq!(o.strings("zones"), ["a"]);
        assert!(o.list("raw").is_empty());
        assert_eq!(o.obj("look").str("font"), "Segoe");
    }

    #[test]
    fn valid_values_kept() {
        let s = schema();
        let o = s.read(&json!({"on": false, "text": "ab", "size": 1.2, "count": 7, "format": "date", "raw": [1, "x"]}));
        assert!(!o.flag("on"));
        assert_eq!(o.str("text"), "ab");
        assert_eq!(o.num64("size"), 1.2);
        assert_eq!(o.num64("count"), 7.0);
        assert_eq!((o.str("format"), o.pick("format")), ("date", 2));
        assert_eq!(o.list("raw"), [json!(1), json!("x")]);
    }

    #[test]
    fn numbers_clamped_and_rounded() {
        let s = schema();
        let o = s.read(&json!({"size": 9, "count": -99}));
        assert_eq!((o.num64("size"), o.num64("count")), (1.5, -5.0));
        let o = s.read(&json!({"size": 0.1, "count": 2.5}));
        assert_eq!((o.num64("size"), o.num64("count")), (0.8, 3.0));
        // Halves go up, as JS's Math.round.
        assert_eq!(s.read(&json!({"count": -2.5})).num64("count"), -2.0);
        assert_eq!(s.read(&json!({"count": 3.4})).num64("count"), 3.0);
    }

    #[test]
    fn enum_outside_values_gives_default() {
        let s = schema();
        let o = s.read(&json!({"format": "Time"}));
        assert_eq!((o.str("format"), o.pick("format")), ("both", 1));
        // A default not in `values` falls back to the first value (`parse` warns; this is lenient).
        let f = Field::new("f", &json!({"type": "enum", "default": "nope", "values": ["a", "b"]}));
        assert_eq!(f.def, json!("a"));
    }

    #[test]
    fn string_lists_filtered() {
        let s = schema();
        let o = s.read(&json!({"zones": ["x", 1, null, "y", {"z": 1}]}));
        assert_eq!(o.strings("zones"), ["x", "y"]);
        assert_eq!(o.list("zones").len(), 2);
    }

    #[test]
    fn nested_object_partial() {
        let s = schema();
        let o = s.read(&json!({"look": {"bold": true, "extra": 1}}));
        let look = o.obj("look");
        assert!(look.flag("bold"));
        assert_eq!(look.str("font"), "Segoe");
        assert!(look.value("extra").is_null()); // not in the schema: dropped
    }

    #[test]
    fn any_passes_through() {
        let s = schema();
        let place = json!({"name": "Madrid", "lat": 40.4});
        assert_eq!(s.read(&json!({"place": place})).value("place"), &place);
        assert!(s.read(&json!({"place": null})).value("place").is_null());
    }

    #[test]
    fn strings_cut_by_chars() {
        let s = schema();
        assert_eq!(s.read(&json!({"text": "ñandú"})).str("text"), "ñan");
        assert_eq!(s.read(&json!({"text": "😀é😀é"})).str("text"), "😀é😀");
        assert_eq!(s.read(&json!({"text": "abc"})).str("text"), "abc");
    }

    #[test]
    fn malformed_schema_is_empty() {
        for bad in ["", "{", "[]", "3", r#"{"a": {"type": "wat", "default": 1}}"#, r#"{"a": {"type": "number", "default": 1}}"#] {
            let s = Schema::parse(bad);
            assert!(s.fields.is_empty(), "{bad}");
            let o = s.read(&json!({"a": 1}));
            assert_eq!((o.flag("a"), o.str("a"), o.num("a"), o.num64("a"), o.pick("a")), (false, "", 0.0, 0.0, 0));
            assert!(o.list("a").is_empty() && o.strings("a").is_empty() && o.value("a").is_null());
            assert!(o.obj("a").str("b").is_empty());
        }
    }

    #[test]
    fn missing_keys_give_zero_values() {
        let s = schema();
        let o = s.read(&json!({}));
        assert_eq!((o.flag("x"), o.str("x"), o.num("x"), o.pick("x"), o.pick("text")), (false, "", 0.0, 0, 0));
        assert!(o.list("x").is_empty() && o.value("x").is_null());
        assert!(!o.obj("x").flag("bold"));
        assert!(!o.obj("text").flag("bold")); // not an object field
    }

    #[test]
    fn check_reports() {
        let bad = |j: &str| check(j).unwrap_err();
        assert!(bad("[]").contains("not an object"));
        assert!(bad(r#"{"a": 1}"#).starts_with("a:"));
        assert!(bad(r#"{"a": {"type": "wat"}}"#).contains("unknown type"));
        assert!(bad(r#"{"a": {"type": "number", "default": 1, "min": 0}}"#).contains("\"min\" and \"max\""));
        assert!(bad(r#"{"a": {"type": "number", "default": 1, "min": 2, "max": 0}}"#).contains("\"min\" > \"max\""));
        assert!(bad(r#"{"a": {"type": "number", "default": 9, "min": 0, "max": 5}}"#).contains("default"));
        assert!(bad(r#"{"a": {"type": "number", "default": 1.5, "min": 0, "max": 5, "int": true}}"#).contains("default"));
        assert!(bad(r#"{"a": {"type": "enum", "default": "x"}}"#).contains("values"));
        assert!(bad(r#"{"a": {"type": "enum", "default": "x", "values": ["y"]}}"#).contains("default"));
        assert!(bad(r#"{"a": {"type": "bool", "default": "true"}}"#).contains("default"));
        assert!(bad(r#"{"a": {"type": "string", "default": "toolong", "max": 3}}"#).contains("default"));
        assert!(bad(r#"{"a": {"type": "list", "default": [1], "of": "string"}}"#).contains("default"));
        assert!(bad(r#"{"o": {"type": "object", "fields": {"b": {"type": "bool"}}}}"#).starts_with("o.b:"));
        assert!(check(r#"{"o": {"type": "object", "fields": {}}, "p": {"type": "any", "default": null}}"#).is_ok());
    }
}
