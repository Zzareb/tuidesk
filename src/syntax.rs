//! Syntax colours in Catppuccin. Tokens are classified once into a few
//! kinds ([`Cat`]) and coloured when drawn, so a theme change needs no
//! re-parse. Grammars come from syntect's bundled set (Python, PHP, JSON,
//! YAML, JavaScript, Rust, Go, C, shell, HTML, Markdown, SQL and more);
//! CSV and TSV become aligned columns, one colour each.

use std::sync::OnceLock;

use syntect::{
    easy::ScopeRangeIterator,
    parsing::{ParseState, Scope, ScopeStack, SyntaxReference, SyntaxSet},
};

use crate::theme::{Rgb, th};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cat {
    Plain,
    Comment,
    Keyword,
    String,
    Escape,
    Regex,
    Number,
    Constant,
    Function,
    Type,
    Key,
    Tag,
    Attribute,
    Param,
    Builtin,
    Operator,
    Punctuation,
    Decorator,
    Heading,
    Bold,
    Italic,
    Link,
    Inserted,
    Deleted,
    Column(u8), // CSV/TSV column, cycling colours
    Header(u8), // CSV/TSV header cell
}

pub type Line = Vec<(Cat, String)>;

impl Cat {
    /// Colour, bold, italic.
    pub fn style(self) -> (Rgb, bool, bool) {
        let t = th();
        let columns = [
            t.blue, t.green, t.peach, t.mauve, t.teal, t.yellow, t.pink, t.sky,
        ];
        match self {
            Cat::Plain => (t.text, false, false),
            Cat::Comment => (t.overlay2, false, true),
            Cat::Keyword => (t.mauve, false, false),
            Cat::String => (t.green, false, false),
            Cat::Escape => (t.pink, false, false),
            Cat::Regex => (t.pink, false, false),
            Cat::Number => (t.peach, false, false),
            Cat::Constant => (t.peach, false, false),
            Cat::Function => (t.blue, false, false),
            Cat::Type => (t.yellow, false, false),
            Cat::Key => (t.blue, false, false),
            Cat::Tag => (t.blue, false, false),
            Cat::Attribute => (t.yellow, false, false),
            Cat::Param => (t.maroon, false, true),
            Cat::Builtin => (t.red, false, false),
            Cat::Operator => (t.sky, false, false),
            Cat::Punctuation => (t.overlay2, false, false),
            Cat::Decorator => (t.peach, false, true),
            Cat::Heading => (t.blue, true, false),
            Cat::Bold => (t.text, true, false),
            Cat::Italic => (t.text, false, true),
            Cat::Link => (t.rosewater, false, false),
            Cat::Inserted => (t.green, false, false),
            Cat::Deleted => (t.red, false, false),
            Cat::Column(i) => (columns[i as usize % columns.len()], false, false),
            Cat::Header(i) => (columns[i as usize % columns.len()], true, false),
        }
    }
}

fn syntaxes() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(SyntaxSet::load_defaults_newlines)
}

/// Scope prefixes, checked from the innermost scope of a token outwards.
fn rules() -> &'static [(Scope, Cat)] {
    static RULES: OnceLock<Vec<(Scope, Cat)>> = OnceLock::new();
    RULES.get_or_init(|| {
        [
            ("comment", Cat::Comment),
            ("punctuation.definition.comment", Cat::Comment),
            ("constant.character.escape", Cat::Escape),
            ("string.regexp", Cat::Regex),
            ("punctuation.definition.string", Cat::String),
            ("string", Cat::String),
            ("constant.numeric", Cat::Number),
            ("constant", Cat::Constant),
            ("variable.language", Cat::Builtin),
            ("variable.parameter", Cat::Param),
            ("variable.function", Cat::Function),
            ("support.function", Cat::Function),
            ("entity.name.function.decorator", Cat::Decorator),
            ("meta.annotation", Cat::Decorator),
            ("entity.name.function", Cat::Function),
            ("entity.name.tag", Cat::Tag),
            ("entity.other.attribute-name", Cat::Attribute),
            ("entity.name.type", Cat::Type),
            ("entity.name.class", Cat::Type),
            ("entity.name.struct", Cat::Type),
            ("entity.name.enum", Cat::Type),
            ("entity.other.inherited-class", Cat::Type),
            ("support.type", Cat::Type),
            ("support.class", Cat::Type),
            ("storage.type", Cat::Keyword),
            ("storage.modifier", Cat::Keyword),
            ("keyword.operator", Cat::Operator),
            ("keyword", Cat::Keyword),
            ("storage", Cat::Keyword),
            ("markup.heading", Cat::Heading),
            ("markup.bold", Cat::Bold),
            ("markup.italic", Cat::Italic),
            ("markup.underline.link", Cat::Link),
            ("markup.raw", Cat::String),
            ("markup.inserted", Cat::Inserted),
            ("markup.deleted", Cat::Deleted),
            ("punctuation", Cat::Punctuation),
        ]
        .iter()
        .filter_map(|(s, cat)| Scope::new(s).ok().map(|s| (s, *cat)))
        .collect()
    })
}

/// Scopes that make a token a key, wherever they are in its stack: JSON
/// object keys, YAML mapping keys, CSS and TOML property names.
fn key_scopes() -> &'static [Scope] {
    static KEYS: OnceLock<Vec<Scope>> = OnceLock::new();
    KEYS.get_or_init(|| {
        [
            "meta.mapping.key",
            "meta.structure.dictionary.key",
            "entity.name.tag.yaml",
            "support.type.property-name",
            "meta.object-literal.key",
        ]
        .iter()
        .filter_map(|s| Scope::new(s).ok())
        .collect()
    })
}

fn classify(stack: &ScopeStack) -> Cat {
    let scopes = &stack.scopes;
    if scopes
        .iter()
        .any(|s| key_scopes().iter().any(|k| k.is_prefix_of(*s)))
    {
        // the quotes and colons around a key stay quiet
        let inner = scopes.last().copied();
        let punct = Scope::new("punctuation").ok();
        if let (Some(inner), Some(p)) = (inner, punct)
            && p.is_prefix_of(inner)
            && !Scope::new("punctuation.definition.string").is_ok_and(|q| q.is_prefix_of(inner))
        {
            return Cat::Punctuation;
        }
        return Cat::Key;
    }
    for scope in scopes.iter().rev() {
        if let Some((_, cat)) = rules()
            .iter()
            .find(|(prefix, _)| prefix.is_prefix_of(*scope))
        {
            return *cat;
        }
    }
    Cat::Plain
}

/// What kind of file this is: "Python", "CSV", "Plain text", ...
pub fn language(name: &str, text: &str) -> String {
    match delimiter(name) {
        Some(b',') => "CSV".into(),
        Some(_) => "TSV".into(),
        None => find_syntax(name, text).map_or("Plain text".into(), |s| s.name.clone()),
    }
}

fn find_syntax<'a>(name: &str, text: &str) -> Option<&'a SyntaxReference> {
    let set = syntaxes();
    let file = name.rsplit('/').next().unwrap_or(name);
    let ext = file.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase());
    let by_name = match file {
        "Makefile" | "makefile" | "GNUmakefile" => set.find_syntax_by_name("Makefile"),
        "Dockerfile" => set.find_syntax_by_extension("Dockerfile"),
        ".bashrc" | ".bash_profile" | ".profile" | ".zshrc" => set.find_syntax_by_extension("sh"),
        _ => None,
    };
    let by_ext = ext.as_deref().and_then(|e| {
        let e = match e {
            "yml" => "yaml",
            "jsonc" | "json5" | "geojson" | "ipynb" => "json",
            "mjs" | "cjs" | "jsx" | "ts" | "tsx" => "js",
            "htm" => "html",
            "markdown" => "md",
            "conf" | "cfg" | "ini" | "toml" | "env" => "ini",
            other => other,
        };
        set.find_syntax_by_extension(e)
    });
    let first = text.lines().next().unwrap_or("");
    by_name
        .or(by_ext)
        .or_else(|| set.find_syntax_by_first_line(first))
        .filter(|s| s.name != "Plain Text")
}

fn delimiter(name: &str) -> Option<u8> {
    let lower = name.to_ascii_lowercase();
    if lower.ends_with(".csv") {
        Some(b',')
    } else if lower.ends_with(".tsv") || lower.ends_with(".tab") {
        Some(b'\t')
    } else {
        None
    }
}

/// Split one CSV/TSV record, keeping quoted fields (with their quotes) whole.
fn fields(line: &str, delim: u8) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for ch in line.chars() {
        match ch {
            '"' => {
                quoted = !quoted;
                cur.push(ch);
            }
            c if c as u32 == delim as u32 && !quoted => out.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    out.push(cur);
    out
}

fn table(text: &str, delim: u8, max_lines: usize) -> Vec<Line> {
    let rows: Vec<Vec<String>> = text
        .lines()
        .take(max_lines)
        .map(|l| fields(l, delim))
        .collect();
    let cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    let mut widths = vec![0usize; cols];
    for row in rows.iter().take(2000) {
        for (i, f) in row.iter().enumerate() {
            widths[i] = widths[i].max(f.chars().count().min(40));
        }
    }
    rows.into_iter()
        .enumerate()
        .map(|(r, row)| {
            let mut line = Line::new();
            let n = row.len();
            for (i, f) in row.into_iter().enumerate() {
                let cat = if r == 0 {
                    Cat::Header(i as u8)
                } else {
                    Cat::Column(i as u8)
                };
                let pad = widths[i].saturating_sub(f.chars().count());
                line.push((cat, f));
                if i + 1 < n {
                    line.push((Cat::Plain, " ".repeat(pad)));
                    line.push((Cat::Punctuation, " │ ".into()));
                }
            }
            line
        })
        .collect()
}

/// Colour the first `max_lines` lines of `text`, a file called `name`.
pub fn highlight(name: &str, text: &str, max_lines: usize) -> Vec<Line> {
    if let Some(d) = delimiter(name) {
        return table(text, d, max_lines);
    }
    let plain = || {
        text.lines()
            .take(max_lines)
            .map(|l| vec![(Cat::Plain, l.to_string())])
            .collect()
    };
    let Some(syntax) = find_syntax(name, text) else {
        return plain();
    };
    let set = syntaxes();
    let mut state = ParseState::new(syntax);
    let mut stack = ScopeStack::new();
    let mut out = Vec::new();
    for raw in text.split_inclusive('\n').take(max_lines) {
        // very long lines (minified files) are shown as they are
        if raw.len() > 4000 {
            out.push(vec![(
                Cat::Plain,
                raw.trim_end_matches(['\n', '\r']).to_string(),
            )]);
            continue;
        }
        let line_nl = if raw.ends_with('\n') {
            raw.to_string()
        } else {
            format!("{raw}\n")
        };
        let Ok(ops) = state.parse_line(&line_nl, set) else {
            return plain();
        };
        let mut line = Line::new();
        for (range, op) in ScopeRangeIterator::new(&ops, &line_nl) {
            let _ = stack.apply(op);
            let piece = line_nl[range].trim_end_matches(['\n', '\r']);
            if piece.is_empty() {
                continue;
            }
            let cat = classify(&stack);
            match line.last_mut() {
                Some((c, s)) if *c == cat => s.push_str(piece),
                _ => line.push((cat, piece.to_string())),
            }
        }
        out.push(line);
    }
    out
}

/// Read a file for display: None for binary files.
pub fn read_text(path: &std::path::Path, limit: usize) -> std::io::Result<Option<String>> {
    use std::io::Read;
    let mut buf = Vec::new();
    std::fs::File::open(path)?
        .take(limit as u64)
        .read_to_end(&mut buf)?;
    if buf.iter().take(8192).any(|&b| b == 0) {
        return Ok(None);
    }
    Ok(Some(String::from_utf8_lossy(&buf).into_owned()))
}

/// The lines as text with 24-bit colour escapes, for printing.
pub fn to_ansi(lines: &[Line]) -> String {
    let mut out = String::new();
    for line in lines {
        for (cat, s) in line {
            let ((r, g, b), bold, italic) = cat.style();
            out.push_str(&format!("\x1b[38;2;{r};{g};{b}m"));
            if bold {
                out.push_str("\x1b[1m");
            }
            if italic {
                out.push_str("\x1b[3m");
            }
            out.push_str(&s.replace('\t', "    "));
            out.push_str("\x1b[0m");
        }
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cats(name: &str, src: &str) -> Vec<(Cat, String)> {
        highlight(name, src, 100)
            .into_iter()
            .flatten()
            .filter(|(_, s)| !s.trim().is_empty())
            .collect()
    }

    fn cat_of(tokens: &[(Cat, String)], text: &str) -> Option<Cat> {
        tokens
            .iter()
            .find(|(_, s)| s.contains(text))
            .map(|(c, _)| *c)
    }

    #[test]
    fn python() {
        let t = cats(
            "a.py",
            "def greet(name):\n    # hi\n    return f\"hi {name}\" + 42\n",
        );
        assert_eq!(cat_of(&t, "def"), Some(Cat::Keyword));
        assert_eq!(cat_of(&t, "greet"), Some(Cat::Function));
        assert_eq!(cat_of(&t, "# hi"), Some(Cat::Comment));
        assert_eq!(cat_of(&t, "42"), Some(Cat::Number));
    }

    #[test]
    fn json_and_yaml_keys() {
        let t = cats("a.json", "{\"name\": \"tuidesk\", \"n\": 3, \"ok\": true}");
        assert_eq!(cat_of(&t, "name"), Some(Cat::Key));
        assert_eq!(cat_of(&t, "tuidesk"), Some(Cat::String));
        assert_eq!(cat_of(&t, "3"), Some(Cat::Number));
        assert_eq!(cat_of(&t, "true"), Some(Cat::Constant));
        let y = cats("a.yaml", "name: tuidesk\ncount: 3\n");
        assert_eq!(cat_of(&y, "name"), Some(Cat::Key));
        assert_eq!(cat_of(&y, "3"), Some(Cat::Number));
    }

    #[test]
    fn php() {
        let t = cats("a.php", "<?php\nfunction hi($who) { echo \"hi\"; }\n");
        assert_eq!(cat_of(&t, "function"), Some(Cat::Keyword));
        assert_eq!(cat_of(&t, "\"hi\""), Some(Cat::String));
    }

    #[test]
    fn csv_columns_line_up() {
        let lines = highlight("a.csv", "name,qty\n\"Smith, J\",10\nx,2\n", 10);
        let text: Vec<String> = lines
            .iter()
            .map(|l| l.iter().map(|(_, s)| s.as_str()).collect())
            .collect();
        assert_eq!(text[0], "name       │ qty");
        assert_eq!(text[1], "\"Smith, J\" │ 10");
        assert_eq!(lines[0][0].0, Cat::Header(0));
        assert_eq!(lines[2][0].0, Cat::Column(0));
        assert_eq!(language("x.tsv", ""), "TSV");
        assert_eq!(language("x.py", ""), "Python");
    }
}
