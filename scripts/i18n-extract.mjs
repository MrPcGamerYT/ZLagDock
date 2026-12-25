// Lists every English text in the dock's sources (and the templates' in zlagdock-core) with its Spanish one, for translators:
// node scripts/i18n-extract.mjs > strings.json   ({"English": "Español", ...})
// The texts are Kit.t("en", "es") in Slint; in Rust t("en", "es") / tr(es, "en", "es"),
// `if es { "es" } else { "en" }` (or `else { crate::lang::en("en") }`), en: / es: fields, Row("en", "es", ...)
// variants and tables of ("en", "es", ...) tuples (desc(), CATS, Start's places...) that go through lang::en;
// a new language is apps/dock/lang/<code>.json with the same keys (lang.rs).
import fs from 'node:fs';
import path from 'node:path';

const root = path.join(path.dirname(new URL(import.meta.url).pathname.replace(/^\/([A-Za-z]:)/, '$1')), '..', 'apps', 'dock');
const S = String.raw`"((?:[^"\\]|\\.)*)"`;
const pats = [
  new RegExp(String.raw`\bt\(\s*${S}\s*,\s*${S}\s*\)`, 'g'), // en, es
  new RegExp(String.raw`\btr\((?:\s*[\w.]+\s*\)\s*\(|\s*[\w.]+\s*,)?\s*${S}\s*,\s*${S}\s*\)`, 'g'), // en, es: tr(es)(..) or tr(es, ..)
  new RegExp(String.raw`\bif\s+(?:\w+\.)?es(?:\.get\(\))?\s*\{\s*${S}\s*\}\s*else\s*\{\s*(?:crate::lang::en\(\s*)?${S}`, 'g'), // es, en
  new RegExp(String.raw`\b((?:[a-z]+[-_])?)en:\s*${S},\s*\1es:\s*${S}`, 'g'), // en: "", es: "" (struct fields)
  new RegExp(String.raw`\b[A-Z]\w*\(\s*${S}\s*,\s*${S}\s*(?:\)|,\s*${S}\s*,\s*${S}\s*\))`, 'g'), // Row(en, es[, en, es])
];
const ARR = String.raw`\[\s*((?:"(?:[^"\\]|\\.)*"\s*,?\s*)+)\]`;
const lists = [
  /\b([a-z]+-)en:\s*(\["[^\]]*\]),\s*\1es:\s*(\["[^\]]*\])/g, // clicks-en: ["", ...], clicks-es: ["", ...]
  new RegExp(String.raw`\bif\s+es\s*\{\s*${ARR}(?:\[\w+\])?\s*\}\s*else\s*\{\s*${ARR}`, 'g'), // if es { ["es", ...][i] } else { ["en", ...][i] }
];
// A table's row, a match arm's or a constant's tuple ("time", "Date & weather", "Fecha y tiempo", 0x4ea8ff):
// its first two literals that read as text (not an id, a glyph or an icon's path) are en, es. Not in tests.
const I = String.raw`(?:"(?:[^"\\]|\\.)*"|\([^()]*\)|[\w:.]+)`;
const row = new RegExp(String.raw`(?:^[ \t]*|=>\s*|=\s*|\bthen_some\(|\bSome\()(\(\s*${I}(?:\s*,\s*${I})+\s*,?\s*\))`, 'gm');
const texty = (s) => s !== '' && !/^[a-z0-9_:.<>-]*$/.test(s) && !s.startsWith('\\u{') && !/^M[\d.]/.test(s);
const un = (s) => JSON.parse(`"${s.replace(/\\u\{([0-9a-fA-F]+)\}/g, (_, h) => String.fromCodePoint(parseInt(h, 16)))}"`);
const out = {};
const add = (en, es) => {
  if (en && en !== 'en' && !en.includes('\\{')) out[un(en)] = un(es); // "en": a language code; \{: a Slint interpolation, no fixed key
};
const walk = (d) => fs.readdirSync(d, { withFileTypes: true }).flatMap((e) => (e.isDirectory() ? walk(path.join(d, e.name)) : [path.join(d, e.name)]));
// Templates' names and lines live with their settings, in zlagdock-core.
const templates = path.join(root, '..', '..', 'crates', 'core', 'src', 'presets', 'catalog.rs');
for (const f of [...walk(root), templates].filter((f) => /\.(rs|slint)$/.test(f))) {
  const src = fs.readFileSync(f, 'utf8');
  pats.forEach((re, i) => {
    for (const m of src.matchAll(re)) {
      if (i === 2) add(m[2], m[1]);
      else if (i === 3) add(m[2], m[3]);
      else {
        add(m[1], m[2]);
        if (i === 4 && m[3] !== undefined) add(m[3], m[4]);
      }
    }
  });
  for (const m of src.matchAll(lists[0])) {
    const [en, es] = [JSON.parse(m[2]), JSON.parse(m[3])];
    en.forEach((e, i) => (out[e] = es[i]));
  }
  for (const m of src.matchAll(lists[1])) {
    const [es, en] = [JSON.parse(`[${m[1].trim().replace(/,$/, '')}]`), JSON.parse(`[${m[2].trim().replace(/,$/, '')}]`)];
    en.forEach((e, i) => (out[e] = es[i]));
  }
  // crate::lang::en("en") with no Spanish beside it.
  for (const m of src.matchAll(new RegExp(String.raw`\blang::en\(\s*${S}\s*\)`, 'g'))) out[un(m[1])] ??= un(m[1]);
  if (f.endsWith('.rs')) {
    for (const m of src.split('#[cfg(test)]')[0].matchAll(row)) {
      const inner = m[1].slice(1, -1);
      for (const t of /\(/.test(inner.replace(new RegExp(S, 'g'), '')) ? inner.match(/\([^()]*\)/g) : [m[1]]) {
        const xs = [...t.matchAll(new RegExp(S, 'g'))].map((x) => x[1]);
        const k = xs.findIndex((x, j) => j + 1 < xs.length && texty(x) && texty(xs[j + 1]));
        if (k >= 0) out[un(xs[k])] ??= un(xs[k + 1]);
      }
    }
  }
}
process.stdout.write(JSON.stringify(out, null, 1) + '\n');
