//! Fingerprints of a tree: a gate's declared inputs, and the canonical tree
//! (SPEC.md, "Input fingerprints", "Canonical tree"), with the synthetic note
//! keys they are filed under.

use std::path::Path;

use crate::format::{is_oid, Names, WRITE};
use crate::git;
use crate::spec::{implicit_inputs, Spec};
use crate::version;

/// Why a fingerprint or a key could not be computed. Every one means "no
/// fingerprint here", which can only cost a skip.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Error {
    /// The spec declares no such gate.
    NotDeclared,
    /// A required path does not exist in the tree.
    MissingPath,
    /// The listing was empty, which would hash alike on every tree.
    EmptyListing,
    /// The listing was not a well-formed `ls-tree` listing.
    Malformed,
    /// git failed, or printed something that is not an object id.
    Git,
    /// No manifest holds a version field: there is nothing to blank.
    NoVersionField,
    /// The blanked fields do not all hold one and the same string (a half bump).
    VersionsDiffer,
    /// The one version string is not SemVer 2.0 without a leading `v`.
    InvalidVersion,
    /// A manifest is malformed, ambiguous, unreadable, over 1 MiB, or a
    /// declared version file is missing or not a regular file. `path` is
    /// root-relative.
    #[non_exhaustive]
    UnreadableManifest { path: String },
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Error::NotDeclared => f.write_str("the spec declares no such gate"),
            Error::MissingPath => f.write_str("a declared path does not exist in this tree"),
            Error::EmptyListing => f.write_str("the declared paths list nothing"),
            Error::Malformed => f.write_str("the tree listing is malformed"),
            Error::Git => f.write_str("git failed"),
            Error::NoVersionField => f.write_str("no manifest holds a version field"),
            Error::VersionsDiffer => f.write_str("the version fields do not all hold one version"),
            Error::InvalidVersion => f.write_str("the version is not a SemVer 2.0 version"),
            Error::UnreadableManifest { path } => write!(
                f,
                "the manifest {path} cannot be read unambiguously: it must exist as a regular UTF-8 file of at most 1 MiB, well formed"
            ),
        }
    }
}

impl std::error::Error for Error {}

/// `hash-object --stdin` of `bytes`, as an object id.
fn hash(root: &Path, bytes: &[u8]) -> Result<String, Error> {
    git::stdout_with_input_in(root, &["hash-object", "--stdin"], bytes)
        .filter(|s| is_oid(s))
        .ok_or(Error::Git)
}

/// The fingerprint of `gate` on `tree`. An empty listing would hash to the
/// same value on every tree and is refused as an assertion.
pub fn fingerprint(root: &Path, tree: &str, spec: &Spec, gate: &str) -> Result<String, Error> {
    let toks = spec.paths_of(gate).ok_or(Error::NotDeclared)?;
    let paths: Vec<String> = toks.iter().map(|t| t.path.clone()).collect();
    // Every REQUIRED token must resolve — one `cat-file --batch-check` for
    // all of them, never one process per token. An optional one is listed if
    // it is there and bound by its absence if it is not.
    let required: Vec<&str> = toks
        .iter()
        .filter(|t| !t.optional)
        .map(|t| t.path.as_str())
        .collect();
    if !required.is_empty() {
        let names: String = required.iter().map(|p| format!("{tree}:{p}\n")).collect();
        let answers =
            git::stdout_with_input_in(root, &["cat-file", "--batch-check"], names.as_bytes())
                .ok_or(Error::Git)?;
        if answers.lines().count() != required.len() {
            return Err(Error::Git);
        }
        if answers.lines().any(|l| l.ends_with(" missing")) {
            return Err(Error::MissingPath);
        }
    }
    let mut args: Vec<String> = vec![
        "ls-tree".into(),
        "-r".into(),
        "-z".into(),
        "--full-tree".into(),
        tree.to_string(),
        "--".into(),
    ];
    args.extend(implicit_inputs(&paths));
    args.extend(paths.iter().cloned());
    let argv: Vec<&str> = args.iter().map(String::as_str).collect();
    let listing = git::stdout_bytes_in(root, &argv).ok_or(Error::Git)?;
    if listing.is_empty() {
        return Err(Error::EmptyListing);
    }
    hash(root, &listing)
}

/// The bytes a fingerprint key is hashed from, under the written names ([`WRITE`]).
pub fn key_preimage(gate: &str, fp: &str) -> String {
    key_preimage_in(&WRITE, gate, fp)
}

/// The bytes a fingerprint key is hashed from, under `names`' domain.
pub fn key_preimage_in(names: &Names, gate: &str, fp: &str) -> String {
    format!("{} {gate} {fp}\n", names.input_domain)
}

/// The synthetic note key for (gate, fingerprint) under the written names ([`WRITE`]): an
/// oid that is not an object, which `git notes` accepts as a key all the same.
pub fn key(root: &Path, gate: &str, fp: &str) -> Result<String, Error> {
    key_in(root, &WRITE, gate, fp)
}

/// The same key under `names`: each name set files its inputs under its own
/// keys, in its own inputs ref.
pub fn key_in(root: &Path, names: &Names, gate: &str, fp: &str) -> Result<String, Error> {
    hash(root, key_preimage_in(names, gate, fp).as_bytes())
}

/// The canonical text of an `ls-tree -r --full-tree` listing (paths quoted by
/// `core.quotePath=true`, so one record is one line): the same lines, except
/// that a regular file (`100644`, `100755`) under the top-level `docs/plans/`
/// has its oid replaced by zeros of the same length. Existence stays; content
/// does not count. Symlinks and gitlinks are never neutralised. `None` for an
/// empty or malformed listing.
pub fn canon_text(listing: &str) -> Option<String> {
    let mut out = String::with_capacity(listing.len());
    for line in listing.lines() {
        let (head, path) = line.split_once('\t')?;
        let mut f = head.split(' ');
        let (mode, kind, oid) = (f.next()?, f.next()?, f.next()?);
        if f.next().is_some() {
            return None;
        }
        // A quoted path keeps its first characters: `"docs/plans/...`.
        let under_plans = path.starts_with("docs/plans/") || path.starts_with("\"docs/plans/");
        if matches!(mode, "100644" | "100755") && under_plans {
            out.push_str(&format!(
                "{mode} {kind} {}\t{path}\n",
                "0".repeat(oid.len())
            ));
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    (!out.is_empty()).then_some(out)
}

/// The canonical fingerprint of `tree`: `canon_text` of its listing, hashed
/// with `git hash-object`.
pub fn canon(root: &Path, tree: &str) -> Result<String, Error> {
    let listing = git::stdout_bytes_in(
        root,
        &[
            "-c",
            "core.quotePath=true",
            "ls-tree",
            "-r",
            "--full-tree",
            tree,
        ],
    )
    .ok_or(Error::Git)?;
    let listing = std::str::from_utf8(&listing).map_err(|_| Error::Malformed)?;
    let text = canon_text(listing).ok_or(Error::Malformed)?;
    hash(root, text.as_bytes())
}

/// The bytes the canonical key is hashed from, under the written names ([`WRITE`]).
pub fn canon_key_preimage(canon: &str) -> String {
    canon_key_preimage_in(&WRITE, canon)
}

/// The bytes the canonical key is hashed from, under `names`' domain.
pub fn canon_key_preimage_in(names: &Names, canon: &str) -> String {
    format!("{} {canon}\n", names.canon_domain)
}

/// The synthetic note key for a canonical fingerprint, in the written inputs
/// ref ([`WRITE`]).
pub fn canon_key(root: &Path, canon: &str) -> Result<String, Error> {
    canon_key_in(root, &WRITE, canon)
}

/// The same key under `names`.
pub fn canon_key_in(root: &Path, names: &Names, canon: &str) -> Result<String, Error> {
    hash(root, canon_key_preimage_in(names, canon).as_bytes())
}

/// The largest manifest the version form reads.
const MAX_MANIFEST_BYTES: usize = 1 << 20;

fn unreadable(path: &str) -> Error {
    Error::UnreadableManifest {
        path: path.to_string(),
    }
}

/// The bytes of a blob of `tree`, refused when over [`MAX_MANIFEST_BYTES`].
fn manifest(root: &Path, tree: &str, path: &str) -> Result<String, Error> {
    let bytes = git::stdout_bytes_in(root, &["cat-file", "blob", &format!("{tree}:{path}")])
        .filter(|b| b.len() <= MAX_MANIFEST_BYTES)
        .ok_or_else(|| unreadable(path))?;
    String::from_utf8(bytes).map_err(|_| unreadable(path))
}

/// The version form of `tree` (SPEC.md, "Version form"): the canonical text
/// with, in every manifest that holds a version field, the blob oid replaced
/// by the oid of the manifest with each version string blanked, and the oid
/// of the root `CHANGELOG.md` zeroed. A bump of the version, and of nothing
/// else, leaves it unchanged.
///
/// It exists only when at least one field is blanked, every blanked field
/// holds the same string, that string is SemVer 2.0 without a leading `v`,
/// and every manifest was read unambiguously: Cargo.toml and Cargo.lock
/// wherever tracked, the root package.json, and each of the spec's
/// `@version-files`. Any other case is an error, which can only cost a skip.
pub fn version_form(root: &Path, tree: &str, spec: &Spec) -> Result<String, Error> {
    let listing = git::stdout_bytes_in(
        root,
        &[
            "-c",
            "core.quotePath=true",
            "ls-tree",
            "-r",
            "--full-tree",
            tree,
        ],
    )
    .ok_or(Error::Git)?;
    let listing = std::str::from_utf8(&listing).map_err(|_| Error::Malformed)?;
    let text = canon_text(listing).ok_or(Error::Malformed)?;

    let file_name = |path: &str| path.rsplit('/').next().unwrap_or(path).to_string();
    let mut tracked: Vec<(String, bool)> = Vec::new();
    for line in text.lines() {
        let (head, path) = line.split_once('\t').ok_or(Error::Malformed)?;
        let regular = head.starts_with("100644 ") || head.starts_with("100755 ");
        tracked.push((path.to_string(), regular));
    }
    let wanted = |path: &str| {
        let name = file_name(path);
        name == "Cargo.toml"
            || name == "Cargo.lock"
            || path == "package.json"
            || spec.version_files.iter().any(|f| f == path)
    };
    for declared in &spec.version_files {
        if !tracked.iter().any(|(p, regular)| p == declared && *regular) {
            return Err(unreadable(declared));
        }
    }
    let manifests: Vec<&str> = tracked
        .iter()
        .filter(|(p, _)| wanted(p))
        .map(|(p, regular)| {
            if *regular {
                Ok(p.as_str())
            } else {
                Err(unreadable(p))
            }
        })
        .collect::<Result<_, _>>()?;

    let mut members = Vec::new();
    let mut sources: Vec<(&str, String)> = Vec::new();
    for path in &manifests {
        let body = manifest(root, tree, path)?;
        if file_name(path) == "Cargo.toml" {
            let name = version::package_name(&body).map_err(|_| unreadable(path))?;
            members.extend(name);
        }
        sources.push((path, body));
    }

    let mut blanked: Vec<(&str, String)> = Vec::new();
    let mut versions: Vec<String> = Vec::new();
    for (path, body) in &sources {
        let name = file_name(path);
        let done = if name == "Cargo.toml" {
            version::blank_cargo_toml(body, &members)
        } else if name == "Cargo.lock" {
            version::blank_cargo_lock(body)
        } else {
            version::blank_json(body.as_bytes())
        }
        .map_err(|_| unreadable(path))?;
        if done.versions.is_empty() {
            continue;
        }
        versions.extend(done.versions);
        blanked.push((path, hash(root, &done.bytes)?));
    }
    let first = versions.first().ok_or(Error::NoVersionField)?;
    if versions.iter().any(|v| v != first) {
        return Err(Error::VersionsDiffer);
    }
    if !version::is_semver(first) {
        return Err(Error::InvalidVersion);
    }

    let mut out = String::with_capacity(text.len());
    for line in text.lines() {
        let (head, path) = line.split_once('\t').ok_or(Error::Malformed)?;
        let regular = head.starts_with("100644 ") || head.starts_with("100755 ");
        let swap = if path == "CHANGELOG.md" && regular {
            let mut f = head.split(' ');
            f.nth(2).map(|oid| "0".repeat(oid.len()))
        } else {
            blanked
                .iter()
                .find(|(p, _)| *p == path)
                .map(|(_, oid)| oid.clone())
        };
        match swap {
            Some(oid) => {
                let mut f = head.split(' ');
                let (mode, kind) = (
                    f.next().ok_or(Error::Malformed)?,
                    f.next().ok_or(Error::Malformed)?,
                );
                out.push_str(&format!("{mode} {kind} {oid}\t{path}\n"));
            }
            None => {
                out.push_str(line);
                out.push('\n');
            }
        }
    }
    hash(root, out.as_bytes())
}

/// The bytes the version key is hashed from.
pub fn version_key_preimage(form: &str) -> String {
    format!("{} {form}\n", crate::format::VERSION_DOMAIN)
}

/// The synthetic note key for a version form, in the written inputs ref.
pub fn version_key(root: &Path, form: &str) -> Result<String, Error> {
    hash(root, version_key_preimage(form).as_bytes())
}

/// The optional paths `gate` declares that `tree` does not hold: their
/// absence is part of its fingerprint, and a producer names them once so a
/// typo stands out. `ls-tree`, not `cat-file -e`: a gitlink whose commit is
/// not in this repository is present all the same.
pub fn absent_optional(root: &Path, tree: &str, spec: &Spec, gate: &str) -> Vec<String> {
    spec.paths_of(gate)
        .unwrap_or(&[])
        .iter()
        .filter(|t| t.optional)
        .filter(|t| git::stdout_in(root, &["ls-tree", tree, "--", &t.path]).is_none())
        .map(|t| t.path.clone())
        .collect()
}
