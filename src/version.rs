//! The version fields of a tree's manifests (SPEC.md, "Version form"): where
//! the version string of `Cargo.toml`, `Cargo.lock`, `package.json` and a
//! declared JSON file sits, found by a strict scanner that refuses anything it
//! cannot read unambiguously. Pure functions over bytes; the tree and the
//! hashing belong to [`crate::fingerprint::version_form`].

/// What every blanked field holds in place of the version string.
pub(crate) const MARK: &str = "@@VERSION@@";

/// A manifest the scanner cannot read unambiguously.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Malformed;

/// A file with its version fields blanked.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Blanked {
    pub bytes: Vec<u8>,
    /// The version string of each blanked field, in file order.
    pub versions: Vec<String>,
}

/// Is `v` a SemVer 2.0 version, with no leading `v` and no blanks?
pub(crate) fn is_semver(v: &str) -> bool {
    let (rest, build) = match v.split_once('+') {
        Some((r, b)) => (r, Some(b)),
        None => (v, None),
    };
    let (core, pre) = match rest.split_once('-') {
        Some((c, p)) => (c, Some(p)),
        None => (rest, None),
    };
    let numeric = |s: &str| {
        !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) && (s == "0" || !s.starts_with('0'))
    };
    let ident =
        |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-');
    let core_ok = {
        let parts: Vec<&str> = core.split('.').collect();
        parts.len() == 3 && parts.iter().all(|p| numeric(p))
    };
    let pre_ok = pre.map_or(true, |p| {
        p.split('.')
            .all(|i| ident(i) && (!i.bytes().all(|b| b.is_ascii_digit()) || numeric(i)))
    });
    let build_ok = build.map_or(true, |b| b.split('.').all(ident));
    core_ok && pre_ok && build_ok
}

/// One thing a TOML file says that the version scanner cares about.
enum Item<'a> {
    /// `[name]` or `[[name]]`, blanks inside removed.
    Header { name: String, array: bool },
    /// `key = value` with a bare key; `value` is the rest of the line and
    /// `at` its byte offset in the file.
    Assign {
        key: &'a str,
        value: &'a str,
        at: usize,
    },
}

/// Brackets and multi-line strings open at the end of the lines read so far.
#[derive(Default)]
struct Open {
    depth: i32,
    multiline: Option<u8>,
}

impl Open {
    fn neutral(&self) -> bool {
        self.depth == 0 && self.multiline.is_none()
    }

    fn advance(&mut self, line: &str) -> Result<(), Malformed> {
        let b = line.as_bytes();
        let mut i = 0;
        while i < b.len() {
            if let Some(q) = self.multiline {
                if b[i..].starts_with(&[q, q, q]) {
                    self.multiline = None;
                    i += 3;
                } else if q == b'"' && b[i] == b'\\' {
                    i += 2;
                } else {
                    i += 1;
                }
                continue;
            }
            match b[i] {
                b'#' => break,
                q @ (b'"' | b'\'') => {
                    if b[i..].starts_with(&[q, q, q]) {
                        self.multiline = Some(q);
                        i += 3;
                        continue;
                    }
                    i += 1;
                    loop {
                        match b.get(i) {
                            None => return Err(Malformed),
                            Some(b'\\') if q == b'"' => i += 2,
                            Some(&c) if c == q => break,
                            Some(_) => i += 1,
                        }
                    }
                }
                b'[' | b'{' => self.depth += 1,
                b']' | b'}' => {
                    self.depth -= 1;
                    if self.depth < 0 {
                        return Err(Malformed);
                    }
                }
                _ => {}
            }
            i += 1;
        }
        Ok(())
    }
}

fn bare_key(k: &str) -> bool {
    !k.is_empty()
        && k.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'.')
}

/// The headers and bare-key assignments of a TOML file, in order. Lines inside
/// a multi-line string or an open array or inline table are never items.
fn items(text: &str) -> Result<Vec<Item<'_>>, Malformed> {
    let mut out = Vec::new();
    let mut open = Open::default();
    let mut offset = 0;
    for raw in text.split_inclusive('\n') {
        let line = raw.strip_suffix('\n').unwrap_or(raw);
        if open.neutral() {
            let t = line.trim_start();
            if t.starts_with('[') {
                let array = t.starts_with("[[");
                let (opener, closer) = if array { (2, "]]") } else { (1, "]") };
                let body = &t[opener..];
                let close = body.find(closer).ok_or(Malformed)?;
                let after = body[close + closer.len()..].trim();
                if !(after.is_empty() || after.starts_with('#')) {
                    return Err(Malformed);
                }
                let name: String = body[..close]
                    .chars()
                    .filter(|c| !c.is_whitespace())
                    .collect();
                out.push(Item::Header { name, array });
            } else if let Some(eq) = t.find('=') {
                let key = t[..eq].trim();
                if bare_key(key) {
                    let at = offset + (line.len() - t.len()) + eq + 1;
                    out.push(Item::Assign {
                        key,
                        value: &t[eq + 1..],
                        at,
                    });
                }
            }
        }
        open.advance(line)?;
        offset += raw.len();
    }
    if open.neutral() {
        Ok(out)
    } else {
        Err(Malformed)
    }
}

/// A basic string at the start of `value`: the byte range of its content in
/// the file (`at` being where `value` starts), and what follows the closing
/// quote. `None` for anything else, a string with an escape included.
fn string_at(value: &str, at: usize) -> Option<(usize, usize, &str)> {
    let v = value.trim_start();
    let lead = at + (value.len() - v.len());
    let rest = v.strip_prefix('"')?;
    if rest.starts_with("\"\"") {
        return None;
    }
    let end = rest.find(['"', '\\'])?;
    (rest.as_bytes()[end] == b'"').then(|| (lead + 1, lead + 1 + end, &rest[end + 1..]))
}

/// A string value that ends its line (a comment may follow).
fn line_string(value: &str, at: usize) -> Result<Option<(usize, usize)>, Malformed> {
    match string_at(value, at) {
        None => Ok(None),
        Some((s, e, after)) => {
            let after = after.trim();
            if after.is_empty() || after.starts_with('#') {
                Ok(Some((s, e)))
            } else {
                Err(Malformed)
            }
        }
    }
}

/// The `version = "=X"` entry of the inline table that starts `value`: the
/// range of `X`. `None` when the table has no such entry; an error when it
/// cannot be read to its end or holds two `version` keys.
fn inline_requirement(value: &str, at: usize) -> Result<Option<(usize, usize)>, Malformed> {
    let v = value.trim_start();
    let b = v.as_bytes();
    let base = at + (value.len() - v.len());
    if b.first() != Some(&b'{') {
        return Ok(None);
    }
    let mut found: Option<(usize, usize)> = None;
    let mut seen_version = false;
    let mut i = 1;
    loop {
        while b.get(i).is_some_and(|c| c.is_ascii_whitespace()) {
            i += 1;
        }
        if b.get(i) == Some(&b'}') {
            return Ok(found);
        }
        let k0 = i;
        while b
            .get(i)
            .is_some_and(|&c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        {
            i += 1;
        }
        let key = &v[k0..i];
        while b.get(i).is_some_and(|c| c.is_ascii_whitespace()) {
            i += 1;
        }
        if key.is_empty() || b.get(i) != Some(&b'=') {
            return Err(Malformed);
        }
        i += 1;
        while b.get(i).is_some_and(|c| c.is_ascii_whitespace()) {
            i += 1;
        }
        let v0 = i;
        let mut depth = 0i32;
        loop {
            match b.get(i) {
                None => return Err(Malformed),
                Some(&q @ (b'"' | b'\'')) => {
                    i += 1;
                    loop {
                        match b.get(i) {
                            None => return Err(Malformed),
                            Some(b'\\') if q == b'"' => i += 2,
                            Some(&c) if c == q => break,
                            Some(_) => i += 1,
                        }
                    }
                }
                Some(b'[' | b'{') => depth += 1,
                Some(b']') => depth -= 1,
                Some(b'}') if depth == 0 => break,
                Some(b'}') => depth -= 1,
                Some(b',') if depth == 0 => break,
                Some(_) => {}
            }
            i += 1;
        }
        if key == "version" {
            if seen_version {
                return Err(Malformed);
            }
            seen_version = true;
            let raw = &v[v0..i];
            if let Some((s, e, after)) = string_at(raw, base + v0) {
                if after.trim().is_empty() && e > s && v.as_bytes()[s - base] == b'=' {
                    found = Some((s + 1, e));
                }
            }
        }
        if b.get(i) == Some(&b',') {
            i += 1;
        }
    }
}

fn dependency_table(name: &str) -> bool {
    ["dependencies", "dev-dependencies", "build-dependencies"]
        .iter()
        .any(|d| name == *d || name.ends_with(&format!(".{d}")))
}

/// Where a header leaves the scanner.
#[derive(PartialEq)]
enum Table {
    Other,
    /// `[package]` or `[workspace.package]`.
    Package,
    /// A dependency table.
    Dependencies,
    /// `[dependencies.<member>]`.
    MemberDependency,
}

fn table_of(name: &str, members: &[String]) -> Table {
    if name == "package" || name == "workspace.package" {
        return Table::Package;
    }
    if dependency_table(name) {
        return Table::Dependencies;
    }
    match name.rsplit_once('.') {
        Some((head, last)) if dependency_table(head) && members.iter().any(|m| m == last) => {
            Table::MemberDependency
        }
        _ => Table::Other,
    }
}

/// `text` with `edits` (byte ranges) replaced by [`MARK`]. Ranges are
/// disjoint; they are applied in order of position.
fn apply(text: &str, mut edits: Vec<(usize, usize)>) -> Vec<u8> {
    edits.sort_unstable();
    let mut out = Vec::with_capacity(text.len());
    let mut at = 0;
    for (s, e) in edits {
        out.extend_from_slice(&text.as_bytes()[at..s]);
        out.extend_from_slice(MARK.as_bytes());
        at = e;
    }
    out.extend_from_slice(&text.as_bytes()[at..]);
    out
}

/// The `[package] name` of a `Cargo.toml`, when it has one.
pub(crate) fn package_name(text: &str) -> Result<Option<String>, Malformed> {
    let mut table = false;
    for item in items(text)? {
        match item {
            Item::Header { name, array } => table = !array && name == "package",
            Item::Assign { key, value, at } if table && key == "name" => {
                if let Some((s, e)) = line_string(value, at)? {
                    return Ok(Some(text[s..e].to_string()));
                }
            }
            Item::Assign { .. } => {}
        }
    }
    Ok(None)
}

/// A `Cargo.toml` with its version fields blanked: `version` of `[package]`
/// and `[workspace.package]`, and the `=X` requirement on a workspace member
/// in a dependency table. A field that appears twice is an error.
pub(crate) fn blank_cargo_toml(text: &str, members: &[String]) -> Result<Blanked, Malformed> {
    let mut edits = Vec::new();
    let mut table = Table::Other;
    let mut package_versions = 0;
    let mut member_versions = 0;
    let mut package_tables = std::collections::HashSet::new();
    for item in items(text)? {
        match item {
            Item::Header { name, array } => {
                table = if array {
                    Table::Other
                } else {
                    table_of(&name, members)
                };
                // A table opened twice is no valid TOML, and would reset the
                // count below: refuse it rather than blank one of two versions.
                if table == Table::Package && !package_tables.insert(name.clone()) {
                    return Err(Malformed);
                }
                package_versions = 0;
                member_versions = 0;
            }
            Item::Assign { key, value, at } => match table {
                Table::Package if key == "version" => {
                    package_versions += 1;
                    if package_versions > 1 {
                        return Err(Malformed);
                    }
                    if let Some(range) = line_string(value, at)? {
                        edits.push(range);
                    }
                }
                Table::Dependencies if members.iter().any(|m| m == key) => {
                    let range = match string_at(value, at) {
                        Some((s, e, _)) => {
                            line_string(value, at)?;
                            (e > s && text.as_bytes()[s] == b'=').then_some((s + 1, e))
                        }
                        None => inline_requirement(value, at)?,
                    };
                    edits.extend(range);
                }
                Table::MemberDependency if key == "version" => {
                    member_versions += 1;
                    if member_versions > 1 {
                        return Err(Malformed);
                    }
                    if let Some((s, e)) = line_string(value, at)? {
                        if e > s && text.as_bytes()[s] == b'=' {
                            edits.push((s + 1, e));
                        }
                    }
                }
                _ => {}
            },
        }
    }
    finish(text, edits)
}

fn finish(text: &str, edits: Vec<(usize, usize)>) -> Result<Blanked, Malformed> {
    let versions = edits.iter().map(|&(s, e)| text[s..e].to_string()).collect();
    Ok(Blanked {
        bytes: apply(text, edits),
        versions,
    })
}

/// A `Cargo.lock` with the version of every source-less `[[package]]` stanza
/// blanked: the workspace's own crates.
pub(crate) fn blank_cargo_lock(text: &str) -> Result<Blanked, Malformed> {
    let mut edits = Vec::new();
    let mut stanza: Option<(Option<(usize, usize)>, bool)> = None;
    let close = |stanza: &mut Option<(Option<(usize, usize)>, bool)>,
                 edits: &mut Vec<(usize, usize)>| {
        if let Some((Some(range), false)) = stanza.take() {
            edits.push(range);
        }
    };
    for item in items(text)? {
        match item {
            Item::Header { name, array } => {
                close(&mut stanza, &mut edits);
                if array && name == "package" {
                    stanza = Some((None, false));
                }
            }
            Item::Assign { key, value, at } => {
                if let Some((range, has_source)) = stanza.as_mut() {
                    match key {
                        "version" => {
                            if range.is_some() {
                                return Err(Malformed);
                            }
                            *range = line_string(value, at)?;
                        }
                        "source" => *has_source = true,
                        _ => {}
                    }
                }
            }
        }
    }
    close(&mut stanza, &mut edits);
    finish(text, edits)
}

/// A JSON document with its top-level `version` string blanked. A document
/// with no such member has no fields; a non-object, a document the scanner
/// cannot read to its end, or two `version` members is an error.
pub(crate) fn blank_json(bytes: &[u8]) -> Result<Blanked, Malformed> {
    let text = std::str::from_utf8(bytes).map_err(|_| Malformed)?;
    let mut scan = Json { b: bytes, i: 0 };
    let version = scan.document()?;
    let edits: Vec<(usize, usize)> = version.into_iter().collect();
    finish(text, edits)
}

struct Json<'a> {
    b: &'a [u8],
    i: usize,
}

impl Json<'_> {
    const DEPTH: usize = 64;

    fn ws(&mut self) {
        while self
            .b
            .get(self.i)
            .is_some_and(|c| matches!(c, b' ' | b'\t' | b'\n' | b'\r'))
        {
            self.i += 1;
        }
    }

    fn eat(&mut self, c: u8) -> Result<(), Malformed> {
        self.ws();
        if self.b.get(self.i) == Some(&c) {
            self.i += 1;
            Ok(())
        } else {
            Err(Malformed)
        }
    }

    /// A string at the cursor: its content range, and whether it holds an escape.
    fn string(&mut self) -> Result<(usize, usize, bool), Malformed> {
        self.eat(b'"')?;
        let s = self.i;
        let mut escaped = false;
        loop {
            match self.b.get(self.i) {
                None => return Err(Malformed),
                Some(b'"') => {
                    self.i += 1;
                    return Ok((s, self.i - 1, escaped));
                }
                Some(b'\\') => {
                    escaped = true;
                    self.i += 2;
                }
                Some(c) if *c < 0x20 => return Err(Malformed),
                Some(_) => self.i += 1,
            }
        }
    }

    fn value(&mut self, depth: usize) -> Result<(), Malformed> {
        if depth > Self::DEPTH {
            return Err(Malformed);
        }
        self.ws();
        match self.b.get(self.i) {
            Some(b'"') => self.string().map(|_| ()),
            Some(b'{') => self.object(depth).map(|_| ()),
            Some(b'[') => {
                self.i += 1;
                self.ws();
                if self.b.get(self.i) == Some(&b']') {
                    self.i += 1;
                    return Ok(());
                }
                loop {
                    self.value(depth + 1)?;
                    self.ws();
                    match self.b.get(self.i) {
                        Some(b',') => self.i += 1,
                        Some(b']') => {
                            self.i += 1;
                            return Ok(());
                        }
                        _ => return Err(Malformed),
                    }
                }
            }
            Some(c) if c.is_ascii_alphabetic() || *c == b'-' || c.is_ascii_digit() => {
                let s = self.i;
                while self
                    .b
                    .get(self.i)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || matches!(c, b'-' | b'+' | b'.'))
                {
                    self.i += 1;
                }
                let word = &self.b[s..self.i];
                let number = word
                    .iter()
                    .all(|c| c.is_ascii_digit() || matches!(c, b'-' | b'+' | b'.' | b'e' | b'E'));
                let ok = matches!(word, b"true" | b"false" | b"null")
                    || (number
                        && std::str::from_utf8(word).is_ok_and(|w| w.parse::<f64>().is_ok()));
                if ok {
                    Ok(())
                } else {
                    Err(Malformed)
                }
            }
            _ => Err(Malformed),
        }
    }

    /// An object at the cursor. At depth 0 it returns the range of the plain
    /// string value of its `version` member; deeper, `None`.
    fn object(&mut self, depth: usize) -> Result<Option<(usize, usize)>, Malformed> {
        self.eat(b'{')?;
        self.ws();
        if self.b.get(self.i) == Some(&b'}') {
            self.i += 1;
            return Ok(None);
        }
        let mut version = None;
        loop {
            self.ws();
            let (ks, ke, key_escaped) = self.string()?;
            // An escaped top-level key could spell `version` past the byte comparison
            // below; any escaped top-level key is refused, without decoding it.
            if depth == 0 && key_escaped {
                return Err(Malformed);
            }
            self.eat(b':')?;
            self.ws();
            if depth == 0 && &self.b[ks..ke] == b"version" {
                if version.is_some() {
                    return Err(Malformed);
                }
                let (s, e, escaped) = self.string()?;
                if escaped {
                    return Err(Malformed);
                }
                version = Some((s, e));
            } else {
                self.value(depth + 1)?;
            }
            self.ws();
            match self.b.get(self.i) {
                Some(b',') => self.i += 1,
                Some(b'}') => {
                    self.i += 1;
                    return Ok(version);
                }
                _ => return Err(Malformed),
            }
        }
    }

    /// The whole document: one object, then the end.
    fn document(&mut self) -> Result<Option<(usize, usize)>, Malformed> {
        let version = self.object(0)?;
        self.ws();
        if self.i != self.b.len() {
            return Err(Malformed);
        }
        Ok(version)
    }
}
