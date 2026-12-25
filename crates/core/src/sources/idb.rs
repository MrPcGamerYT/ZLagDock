//! Chromium's IndexedDB as it sits on disk (a LevelDB folder), read-only: apps built on WebView2
//! keep their data there (the new Outlook's offline mailbox, agenda.rs). No dependency: LevelDB's
//! tables and log, Snappy, IndexedDB's key layout and V8's value serialization are small enough
//! to read here. Nothing is written or locked: the app keeps the folder open and the files are
//! read with sharing; one a compaction deletes midway is an `Err` (ask again).
use serde_json::{Map, Number, Value};
use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::{fs, io};

/// Every record of the object stores named `store` in the databases whose name starts with
/// `db_prefix`, as JSON. None: no such store (the app hasn't created it).
pub fn read_store(dir: &Path, db_prefix: &str, store: &str) -> io::Result<Option<Vec<Value>>> {
    let files = load(dir)?;
    // Database names (global metadata) and object store names (each database's metadata).
    let meta = live(&files, |k| prefix(k).is_some_and(|p| p.os == 0 && p.ix == 0));
    let mut names: HashMap<u64, String> = HashMap::new();
    let mut stores: Vec<(u64, u64, String)> = Vec::new();
    for (k, v) in &meta {
        let Some(p) = prefix(k) else { continue };
        let mut i = p.len;
        match (p.db, k.get(i)) {
            // DatabaseNameKey: origin, name → database id.
            (0, Some(&201)) => {
                i += 1;
                let (Some(_origin), Some(name)) = (str_with_len(k, &mut i), str_with_len(k, &mut i)) else { continue };
                if let Some(id) = varint(v, &mut 0) {
                    names.insert(id, name);
                }
            }
            // ObjectStoreMetaDataKey: store id, then 0 = its name.
            (db, Some(&50)) if db != 0 => {
                i += 1;
                if let Some(id) = varint(k, &mut i)
                    && k.get(i) == Some(&0)
                {
                    stores.push((db, id, utf16_be(v)));
                }
            }
            _ => {}
        }
    }
    let want: HashSet<(u64, u64)> = stores
        .into_iter()
        .filter(|(db, _, name)| name == store && names.get(db).is_some_and(|n| n.starts_with(db_prefix)))
        .map(|(db, id, _)| (db, id))
        .collect();
    if want.is_empty() {
        return Ok(None);
    }
    // The stores' records: index id 1 is the object store's own data.
    let recs = live(&files, |k| prefix(k).is_some_and(|p| p.ix == 1 && want.contains(&(p.db, p.os))));
    Ok(Some(recs.values().filter_map(|v| record(v)).collect()))
}

/* ---------------- LevelDB ---------------- */

/// The folder's tables and logs, read whole (`true`: a log).
fn load(dir: &Path) -> io::Result<Vec<(bool, Vec<u8>)>> {
    let mut out = Vec::new();
    for e in fs::read_dir(dir)? {
        let p = e?.path();
        match p.extension().and_then(|x| x.to_str()) {
            Some("ldb" | "sst") => out.push((false, fs::read(&p)?)),
            Some("log") => out.push((true, fs::read(&p)?)),
            _ => {}
        }
    }
    Ok(out)
}

/// The live value of every key `keep` wants: the newest sequence number wins, deleted keys drop.
/// (Every file is read, not just the manifest's: a table a compaction has replaced but not yet
/// deleted only holds older sequence numbers.)
fn live(files: &[(bool, Vec<u8>)], keep: impl Fn(&[u8]) -> bool) -> HashMap<Vec<u8>, Vec<u8>> {
    let mut best: HashMap<Vec<u8>, (u64, bool, Vec<u8>)> = HashMap::new();
    let mut put = |k: &[u8], seq: u64, kind: u8, v: &[u8]| {
        if !keep(k) || best.get(k).is_some_and(|o| o.0 >= seq) {
            return;
        }
        best.insert(k.to_vec(), (seq, kind == 1, v.to_vec()));
    };
    for (is_log, data) in files {
        if *is_log {
            log(data, &mut put);
        } else {
            _ = table(data, &mut put);
        }
    }
    best.into_iter().filter(|(_, (_, alive, _))| *alive).map(|(k, (_, _, v))| (k, v)).collect()
}

fn varint(b: &[u8], i: &mut usize) -> Option<u64> {
    let mut r = 0u64;
    let mut shift = 0;
    loop {
        let c = *b.get(*i)?;
        *i += 1;
        if shift >= 64 {
            return None;
        }
        r |= u64::from(c & 0x7F) << shift;
        if c < 0x80 {
            return Some(r);
        }
        shift += 7;
    }
}

fn le_u32(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

fn le_u64(b: &[u8], at: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(at..at.checked_add(8)?)?.try_into().ok()?))
}

/// Raw Snappy (LevelDB's block compression, and IndexedDB's for large values).
fn snappy(b: &[u8]) -> Option<Vec<u8>> {
    let mut i = 0;
    let n = varint(b, &mut i)? as usize;
    if n > 256 << 20 {
        return None;
    }
    let mut out = Vec::with_capacity(n);
    while i < b.len() {
        let tag = b[i];
        i += 1;
        let (len, off) = match tag & 3 {
            0 => {
                let mut len = usize::from(tag >> 2);
                if len >= 60 {
                    let k = len - 59;
                    len = b.get(i..i + k)?.iter().rev().fold(0usize, |a, &x| a << 8 | usize::from(x));
                    i += k;
                }
                out.extend_from_slice(b.get(i..i.checked_add(len + 1)?)?);
                i += len + 1;
                continue;
            }
            1 => {
                let off = (usize::from(tag >> 5) << 8) | usize::from(*b.get(i)?);
                i += 1;
                (usize::from((tag >> 2) & 7) + 4, off)
            }
            2 => {
                let off = usize::from(u16::from_le_bytes(b.get(i..i + 2)?.try_into().ok()?));
                i += 2;
                (usize::from(tag >> 2) + 1, off)
            }
            _ => {
                let off = le_u32(b, i)? as usize;
                i += 4;
                (usize::from(tag >> 2) + 1, off)
            }
        };
        if off == 0 || off > out.len() || out.len() + len > n {
            return None;
        }
        // Byte by byte: the copy may overlap what it's writing (a run).
        let start = out.len() - off;
        for k in 0..len {
            out.push(out[start + k]);
        }
    }
    (out.len() == n).then_some(out)
}

/// A table block's (key, value) entries (keys share prefixes with the previous one).
fn block_entries(blk: &[u8], mut f: impl FnMut(&[u8], &[u8])) -> Option<()> {
    let restarts = le_u32(blk, blk.len().checked_sub(4)?)? as usize;
    let end = blk.len().checked_sub(4 + 4 * restarts)?;
    let mut i = 0;
    let mut key: Vec<u8> = Vec::new();
    while i < end {
        let shared = varint(blk, &mut i)? as usize;
        let own = varint(blk, &mut i)? as usize;
        let vlen = varint(blk, &mut i)? as usize;
        if shared > key.len() {
            return None;
        }
        key.truncate(shared);
        key.extend_from_slice(blk.get(i..i.checked_add(own)?)?);
        i += own;
        f(&key, blk.get(i..i.checked_add(vlen)?)?);
        i += vlen;
    }
    Some(())
}

/// A block by its handle: its bytes, then a compression byte (0 none, 1 Snappy) and a CRC.
fn read_block(data: &[u8], off: usize, size: usize) -> Option<Cow<'_, [u8]>> {
    let end = off.checked_add(size)?;
    let raw = data.get(off..end)?;
    match data.get(end)? {
        0 => Some(Cow::Borrowed(raw)),
        1 => snappy(raw).map(Cow::Owned),
        _ => None,
    }
}

const TABLE_MAGIC: u64 = 0xdb47_7524_8b80_fb57;

/// A table (.ldb): the footer points at the index block, whose values point at the data blocks.
/// Keys end with 8 bytes: sequence number << 8 | kind (1 value, 0 deletion).
fn table(data: &[u8], put: &mut impl FnMut(&[u8], u64, u8, &[u8])) -> Option<()> {
    let footer = data.len().checked_sub(48)?;
    if le_u64(data, data.len() - 8)? != TABLE_MAGIC {
        return None;
    }
    let mut i = footer;
    varint(data, &mut i)?; // the metaindex block (filters): not needed
    varint(data, &mut i)?;
    let (io, isz) = (varint(data, &mut i)? as usize, varint(data, &mut i)? as usize);
    let index = read_block(data, io, isz)?;
    let mut handles = Vec::new();
    block_entries(&index, |_, h| {
        let mut j = 0;
        if let (Some(o), Some(s)) = (varint(h, &mut j), varint(h, &mut j)) {
            handles.push((o as usize, s as usize));
        }
    })?;
    for (o, s) in handles {
        let Some(blk) = read_block(data, o, s) else { continue };
        block_entries(&blk, |k, v| {
            if let Some(at) = k.len().checked_sub(8)
                && let Some(tag) = le_u64(k, at)
            {
                put(&k[..at], tag >> 8, (tag & 0xFF) as u8, v);
            }
        });
    }
    Some(())
}

const LOG_BLOCK: usize = 32 * 1024;

/// The log (.log): 32 KB blocks of records (whole, or first / middle / last fragments), each
/// record a write batch.
fn log(data: &[u8], put: &mut impl FnMut(&[u8], u64, u8, &[u8])) {
    let mut rec: Vec<u8> = Vec::new();
    let mut i = 0;
    while i + 7 <= data.len() {
        let left = LOG_BLOCK - i % LOG_BLOCK;
        if left < 7 {
            i += left; // a block's trailer, too short for a header
            continue;
        }
        let len = usize::from(u16::from_le_bytes([data[i + 4], data[i + 5]]));
        let kind = data[i + 6];
        let Some(frag) = data.get(i + 7..i + 7 + len) else { break };
        i += 7 + len;
        match kind {
            1 => {
                _ = batch(frag, &mut *put);
            }
            2 => {
                rec.clear();
                rec.extend_from_slice(frag);
            }
            3 => rec.extend_from_slice(frag),
            4 => {
                rec.extend_from_slice(frag);
                _ = batch(&rec, &mut *put);
                rec.clear();
            }
            // Zeros (space written ahead): nothing more in this block.
            _ => {
                if i % LOG_BLOCK != 0 {
                    i += LOG_BLOCK - i % LOG_BLOCK;
                }
            }
        }
    }
}

/// A write batch: first sequence number, count, then puts (1, key, value) and deletes (0, key).
fn batch(r: &[u8], put: &mut impl FnMut(&[u8], u64, u8, &[u8])) -> Option<()> {
    let seq = le_u64(r, 0)?;
    let n = le_u32(r, 8)?;
    let mut j = 12;
    for k in 0..u64::from(n) {
        let kind = *r.get(j)?;
        j += 1;
        let kl = varint(r, &mut j)? as usize;
        let key = r.get(j..j.checked_add(kl)?)?;
        j += kl;
        let v: &[u8] = if kind == 1 {
            let vl = varint(r, &mut j)? as usize;
            let v = r.get(j..j.checked_add(vl)?)?;
            j += vl;
            v
        } else {
            &[]
        };
        put(key, seq + k, kind, v);
    }
    Some(())
}

/* ---------------- IndexedDB ---------------- */

/// A key's prefix: database, object store and index ids (index 0: metadata, 1: records).
struct Prefix {
    db: u64,
    os: u64,
    ix: u64,
    /// Bytes it takes.
    len: usize,
}

/// First byte: the three ids' byte lengths (3, 3 and 2 bits, minus one); then the ids, little-endian.
fn prefix(k: &[u8]) -> Option<Prefix> {
    let b = *k.first()?;
    let (dl, ol, il) = (usize::from(b >> 5) + 1, usize::from((b >> 2) & 7) + 1, usize::from(b & 3) + 1);
    let int = |at: usize, n: usize| Some(k.get(at..at + n)?.iter().rev().fold(0u64, |a, &x| a << 8 | u64::from(x)));
    Some(Prefix { db: int(1, dl)?, os: int(1 + dl, ol)?, ix: int(1 + dl + ol, il)?, len: 1 + dl + ol + il })
}

fn utf16_be(b: &[u8]) -> String {
    let units: Vec<u16> = b.chunks_exact(2).map(|c| u16::from_be_bytes([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units)
}

/// A length (in UTF-16 units) and that many big-endian units.
fn str_with_len(b: &[u8], i: &mut usize) -> Option<String> {
    let n = varint(b, i)? as usize;
    let s = b.get(*i..i.checked_add(n.checked_mul(2)?)?)?;
    *i += 2 * n;
    Some(utf16_be(s))
}

/// A record's value: IndexedDB's version, maybe Snappy, Blink's envelope, then V8's serialization.
fn record(v: &[u8]) -> Option<Value> {
    let mut i = 0;
    varint(v, &mut i)?;
    let mut b = Cow::Borrowed(v.get(i..)?);
    // 0xFF 0x11: wrapped by IndexedDB: 2 Snappy, 1 moved to a blob file (very large values: skipped).
    if b.len() >= 3 && b[0] == 0xFF && b[1] == 0x11 {
        if b[2] != 2 {
            return None;
        }
        b = Cow::Owned(snappy(&b[3..])?);
    }
    // Blink: 0xFF, its version, and from version 21 a trailer offset (0xFE, 8 + 4 bytes).
    let mut j = 0;
    if b.first() == Some(&0xFF) {
        j = 1;
        let ver = varint(&b, &mut j)?;
        if ver >= 21 && b.get(j) == Some(&0xFE) {
            j += 13;
        }
    }
    V8 { b: b.get(j..)?, i: 0, refs: Vec::new(), depth: 0 }.value()
}

/// V8's ValueSerializer format, the parts plain data uses: objects, arrays, strings, numbers,
/// booleans, dates (as ms) and back references. Anything else fails the record.
struct V8<'a> {
    b: &'a [u8],
    i: usize,
    /// Objects, arrays and dates in the order they began (`^` refers to them by index).
    refs: Vec<Value>,
    depth: u32,
}

impl V8<'_> {
    fn byte(&mut self) -> Option<u8> {
        let c = *self.b.get(self.i)?;
        self.i += 1;
        Some(c)
    }

    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn var(&mut self) -> Option<u64> {
        varint(self.b, &mut self.i)
    }

    fn bytes(&mut self, n: usize) -> Option<&[u8]> {
        let s = self.b.get(self.i..self.i.checked_add(n)?)?;
        self.i += n;
        Some(s)
    }

    fn f64(&mut self) -> Option<f64> {
        Some(f64::from_le_bytes(self.bytes(8)?.try_into().ok()?))
    }

    fn value(&mut self) -> Option<Value> {
        self.depth += 1;
        let v = if self.depth > 64 { None } else { self.one() };
        self.depth -= 1;
        v
    }

    /// Reserve an id for an object or array now, fill it in when it's complete.
    fn begin(&mut self) -> usize {
        self.refs.push(Value::Null);
        self.refs.len() - 1
    }

    fn one(&mut self) -> Option<Value> {
        // Padding (0) and version headers (0xFF n) can come before a value.
        let t = loop {
            match self.byte()? {
                0 => {}
                0xFF => {
                    self.var()?;
                }
                t => break t,
            }
        };
        let num = |d: f64| Number::from_f64(d).map_or(Value::Null, Value::Number);
        Some(match t {
            b'_' | b'0' => Value::Null, // undefined, null
            b'T' => Value::Bool(true),
            b'F' => Value::Bool(false),
            b'I' => {
                let z = self.var()?;
                Value::from((z >> 1) as i64 ^ -((z & 1) as i64))
            }
            b'U' => Value::from(self.var()?),
            b'N' => num(self.f64()?),
            b'"' => {
                let n = self.var()? as usize;
                Value::String(self.bytes(n)?.iter().map(|&c| char::from(c)).collect()) // Latin-1
            }
            b'c' => {
                let n = self.var()? as usize;
                let units: Vec<u16> = self.bytes(n)?.chunks_exact(2).map(|c| u16::from_le_bytes([c[0], c[1]])).collect();
                Value::String(String::from_utf16_lossy(&units))
            }
            b'S' => {
                let n = self.var()? as usize;
                Value::String(String::from_utf8_lossy(self.bytes(n)?).into_owned())
            }
            b'D' => {
                let v = num(self.f64()?);
                self.refs.push(v.clone());
                v
            }
            b'^' => {
                let id = self.var()? as usize;
                self.refs.get(id).cloned().unwrap_or(Value::Null)
            }
            b'o' => {
                let id = self.begin();
                let mut m = Map::new();
                while self.peek()? != b'{' {
                    let k = match self.value()? {
                        Value::String(s) => s,
                        k => k.to_string(),
                    };
                    let v = self.value()?;
                    m.insert(k, v);
                }
                self.i += 1;
                self.var()?; // property count
                let v = Value::Object(m);
                self.refs[id] = v.clone();
                v
            }
            b'A' => {
                let id = self.begin();
                let n = self.var()? as usize;
                let mut a = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    if self.peek()? == b'-' {
                        self.i += 1; // a hole
                        a.push(Value::Null);
                    } else {
                        a.push(self.value()?);
                    }
                }
                // Named properties on the array (none in plain data): skipped.
                while self.peek()? != b'$' {
                    self.value()?;
                    self.value()?;
                }
                self.i += 1;
                self.var()?;
                self.var()?;
                let v = Value::Array(a);
                self.refs[id] = v.clone();
                v
            }
            b'a' => {
                let id = self.begin();
                let n = self.var()? as usize;
                if n > 100_000 {
                    return None;
                }
                let mut a = vec![Value::Null; n];
                while self.peek()? != b'@' {
                    let k = self.value()?;
                    let v = self.value()?;
                    if let Some(slot) = k.as_u64().and_then(|k| a.get_mut(k as usize)) {
                        *slot = v;
                    }
                }
                self.i += 1;
                self.var()?;
                self.var()?;
                let v = Value::Array(a);
                self.refs[id] = v.clone();
                v
            }
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn snappy_runs() {
        // "abc", then a 9-byte copy 3 back (overlapping itself).
        assert_eq!(snappy(&[12, 0x08, b'a', b'b', b'c', 0x15, 3]).as_deref(), Some(&b"abcabcabcabc"[..]));
        assert_eq!(snappy(&[4, 0x0C, b'a', b'b', b'c', b'd']).as_deref(), Some(&b"abcd"[..]));
        assert_eq!(snappy(&[5, 0x0C, b'a', b'b', b'c', b'd']), None); // wrong length
        assert_eq!(snappy(&[4, 0x15, 9]), None); // copy from before the start
    }

    #[test]
    fn v8_values() {
        // {"a": 2, "s": "é", "l": [true, null]}
        let b = [
            0xFF, 0x0F, b'o', b'"', 1, b'a', b'I', 4, b'"', 1, b's', b'"', 1, 0xE9, b'"', 1, b'l', b'A', 2, b'T', b'0', b'$', 0, 2, b'{', 3,
        ];
        let v = V8 { b: &b, i: 0, refs: Vec::new(), depth: 0 }.value();
        assert_eq!(v, Some(json!({"a": 2, "s": "é", "l": [true, null]})));
        // {"x": {"k": true}, "y": <the same object>}; negative ints.
        let b = [b'o', b'"', 1, b'x', b'o', b'"', 1, b'k', b'T', b'{', 1, b'"', 1, b'y', b'^', 1, b'"', 1, b'n', b'I', 5, b'{', 3];
        let v = V8 { b: &b, i: 0, refs: Vec::new(), depth: 0 }.value();
        assert_eq!(v, Some(json!({"x": {"k": true}, "y": {"k": true}, "n": -3})));
        // Unknown tags fail the record instead of guessing.
        assert_eq!(V8 { b: b"R", i: 0, refs: Vec::new(), depth: 0 }.value(), None);
    }

    #[test]
    fn key_prefixes() {
        // One byte each: database 3, store 10, index 1.
        let p = prefix(&[0x00, 3, 10, 1, 0xAA]).unwrap();
        assert_eq!((p.db, p.os, p.ix, p.len), (3, 10, 1, 4));
        // A two-byte database id (300).
        let p = prefix(&[0x20, 0x2C, 0x01, 0, 0]).unwrap();
        assert_eq!((p.db, p.os, p.ix, p.len), (300, 0, 0, 5));
        assert_eq!(str_with_len(&[2, 0, b'h', 0, b'i'], &mut 0).as_deref(), Some("hi"));
    }

    #[test]
    fn log_and_blocks() {
        // A batch (seq 7: put "k" = "v", delete "d") in one full log record.
        let mut rec = 7u64.to_le_bytes().to_vec();
        rec.extend(2u32.to_le_bytes());
        rec.extend([1, 1, b'k', 1, b'v', 0, 1, b'd']);
        let mut data = vec![0, 0, 0, 0, rec.len() as u8, 0, 1];
        data.extend(&rec);
        let mut got = Vec::new();
        log(&data, &mut |k: &[u8], seq: u64, kind: u8, v: &[u8]| got.push((k.to_vec(), seq, kind, v.to_vec())));
        assert_eq!(got, [(b"k".to_vec(), 7, 1, b"v".to_vec()), (b"d".to_vec(), 8, 0, vec![])]);
        // A block: "ab" = 1, "ac" = 2 (sharing "a"), one restart.
        let blk = [0, 2, 1, b'a', b'b', 1, 1, 1, 1, b'c', 2, 0, 0, 0, 0, 1, 0, 0, 0];
        let mut kv = Vec::new();
        block_entries(&blk, |k, v| kv.push((k.to_vec(), v.to_vec())));
        assert_eq!(kv, [(b"ab".to_vec(), vec![1]), (b"ac".to_vec(), vec![2])]);
    }
}
