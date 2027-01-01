//! The verifier: given a repository and an `allowed_signers`, what does a
//! valid attestation cover for the tree checked out there?
//!
//! `SPEC.md` is the contract; this module and `verify.sh` are two
//! implementations of it, kept honest by `tests/conformance.sh`.
//!
//! Every failure is the same failure. No note, no signers file, an unreadable
//! key, a tree that moved, a signature that does not verify — all mean "not
//! covered", and not covered means the caller runs its tests. Nothing here can
//! let an untested tree skip CI; it can only cost a redundant run. That is why
//! this module returns verdicts rather than errors.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};

use crate::fingerprint::{canon, canon_key_in, fingerprint, key_in, version_form, version_key};
use crate::format::{
    canon_claim, field, input_fp, platform_matches, split_blocks, version_claim, Names,
    LOCAL_PREFIX, MAX_BLOCKS, SUMMIT,
};
use crate::git;
use crate::notes::{sync_mirrors_of, Mirror};
use crate::spec::{plan_exempt, AtError, PlanExempt, Spec, DEPRECATED_OPT_OUT, SPEC_PATHS};

/// How many signatures one invocation verifies, over every candidate. A
/// verification is one call of [`verify`]; blocks the cheap checks reject and
/// blocks already judged do not count.
pub const MAX_VERIFICATIONS: usize = 64;

/// What the verifier concluded, and how it got there.
///
/// The trail is not decoration. Fail-open's worst property is silence: when a
/// skip does not happen, nothing tells you whether the attestation was absent,
/// stale, signed by another key, or minted on another platform. Carrying the
/// reasons out of the same code path that made the decision is what keeps
/// `explain` from becoming a second, drifting implementation of `covered`.
#[non_exhaustive]
pub struct Verdict {
    /// Covered gate names, first-appearance order, no duplicates. Empty means
    /// nothing is covered.
    pub gates: Vec<String>,
    pub trail: Vec<String>,
    /// What became of `refs/notes/greensummit` and `…-inputs`, in that
    /// order; `None` when the verifier stopped before reading any notes.
    pub notes: Option<(Mirror, Mirror)>,
    /// The namespace of every name set a block verified under (`greensummit`), first-appearance order. Shown even without `explain`:
    /// it is the line the rollout counts.
    pub verified_under: Vec<String>,
    /// Lines that report a change to the repository's refs. They are shown
    /// even without `explain`: data went away, and they say how to restore it.
    pub loud: Vec<String>,
    /// Lines that say something committed is deprecated, also in the trail
    /// where they arose. Shown even without `explain`, so the repository
    /// hears it before the old form stops working.
    pub warnings: Vec<String>,
}

impl Verdict {
    /// Nothing covered, for one reason, before any notes were read: what a
    /// caller reports when it cannot even start (no signers file, say).
    pub fn nothing(reason: impl Into<String>) -> Self {
        Verdict {
            gates: Vec::new(),
            trail: vec![reason.into()],
            notes: None,
            verified_under: Vec::new(),
            loud: Vec::new(),
            warnings: Vec::new(),
        }
    }
}

/// Whether a notes ref holds a note for an object: a note that is there,
/// readable or not, valid or not, is the one the object is judged by; only
/// `NoNote` lets the lookup go on to the next ref (the inputs ref).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lookup {
    NoNote,
    Found,
}

/// The way a verified block covers a gate, as the trail names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Route {
    Tree,
    CanonicalTree,
    InputFingerprint,
    VersionForm,
}

impl Route {
    /// What follows the signer or the platform: the route, and for a route
    /// that judges gate by gate, the gates it covered.
    fn tag(self, gates: &str) -> String {
        match self {
            Route::Tree => String::new(),
            Route::CanonicalTree => " (by canonical tree)".into(),
            Route::InputFingerprint => format!(" (by input fingerprint: {gates})"),
            Route::VersionForm => format!(" (by version form: {gates})"),
        }
    }

    /// The line for gates covered on a platform this leg accepts.
    fn covered_line(self, signer: &str, ran_on: &str, gates: &str) -> String {
        let tag = self.tag(gates);
        match self {
            Route::Tree | Route::CanonicalTree => {
                format!("covered by {signer} on {ran_on}{tag}: {gates}")
            }
            Route::InputFingerprint | Route::VersionForm => {
                format!("covered by {signer} on {ran_on}{tag}")
            }
        }
    }
}

/// Record a reason, unless it repeats the one before it.
fn push_reason(trail: &mut Vec<String>, reason: String) {
    if trail.last() != Some(&reason) {
        trail.push(reason);
    }
}

/// Record the line of `route`. A block covered gate by gate can write two
/// lines, so a second block alike would repeat them out of step: those are
/// recorded only when the trail does not hold them yet.
fn push_route_reason(trail: &mut Vec<String>, route: Route, reason: String) {
    let by_gate = matches!(route, Route::InputFingerprint | Route::VersionForm);
    if !(by_gate && trail.contains(&reason)) {
        push_reason(trail, reason);
    }
}

/// A lock a killed git left on a MIRROR fails every later update of it; say
/// so, with the command, rather than lose coverage in silence.
fn lock_reason(root: &Path, notes_ref: &str) -> Option<String> {
    let lock = format!("refs/notes/{notes_ref}.lock");
    let path = git::stdout_in(root, &["rev-parse", "--git-path", &lock])?;
    // `--git-path` answers relative to where git ran.
    let path = root.join(path).display().to_string();
    Path::new(&path).exists().then(|| {
        format!("a git that was killed left a lock on refs/notes/{notes_ref}; if no git is running: rm {path}")
    })
}

/// The line that says why a mirror was not judged, if it was not.
fn state_reason(notes_ref: &str, state: Mirror) -> Option<String> {
    match state {
        Mirror::Unreachable => Some(format!(
            "cannot fetch refs/notes/{notes_ref} from origin (no credentials? persist-credentials: false?); local mirror not judged, running everything"
        )),
        Mirror::TimedOut => Some(format!(
            "origin did not answer within {} s for refs/notes/{notes_ref}; local mirror not judged, running everything",
            git::REMOTE_BUDGET_SECS
        )),
        Mirror::Unwritable => Some(format!(
            "cannot update refs/notes/{notes_ref} to origin's copy; local mirror not judged"
        )),
        Mirror::Undeletable => Some(format!(
            "origin has no refs/notes/{notes_ref} but the local mirror could not be deleted (read-only .git?); local mirror not judged"
        )),
        _ => None,
    }
}

/// Where a repository keeps its `allowed_signers` when the caller does not say.
///
/// Resolved from the REPOSITORY ROOT, not the working directory. A workflow
/// that sets `working-directory` — a monorepo matrix running inside
/// `packages/<x>` — puts the step in a subdirectory, where a relative
/// `.github/allowed_signers` does not exist. The verifier would then find no
/// signers, cover nothing, and fail open FOREVER: the suite still runs, CI
/// still passes, and nothing anywhere says the gate is dead.
pub fn default_signers(dir: &Path) -> Option<PathBuf> {
    let root = git::stdout_in(dir, &["rev-parse", "--show-toplevel"]).map(PathBuf::from);
    [".forgejo/allowed_signers", ".github/allowed_signers"]
        .into_iter()
        .map(|rel| match &root {
            Some(root) => root.join(rel),
            None => dir.join(rel),
        })
        .find(|p| p.exists())
}

/// A caller-supplied signers path, resolved the way the default is: relative
/// to the REPOSITORY ROOT, not the working directory. Absolute paths pass
/// through.
pub fn resolve_signers(dir: &Path, given: &str) -> PathBuf {
    let path = PathBuf::from(given);
    if path.is_absolute() {
        return path;
    }
    match git::stdout_in(dir, &["rev-parse", "--show-toplevel"]) {
        Some(root) => PathBuf::from(root).join(path),
        None => dir.join(path),
    }
}

/// Add names not already present, keeping first-appearance order.
pub(crate) fn union<'a>(into: &mut Vec<String>, names: impl Iterator<Item = &'a str>) {
    for name in names {
        if !into.iter().any(|g| g == name) {
            into.push(name.to_string());
        }
    }
}

/// The uniform rule, as a pure function: a gate of a verified block is
/// covered if the block's tree IS the checked-out tree, or its canonical tree
/// is the checked-out one's, or if the block claims a fingerprint for that gate
/// equal to the one computed here.
pub fn covered_gates<'a>(
    tree_matches: bool,
    canon_matches: bool,
    gates: &'a str,
    fp_of_block: impl Fn(&str) -> Option<&'a str>,
    mut fp_head: impl FnMut(&str) -> Option<String>,
) -> Vec<String> {
    let mut out = Vec::new();
    for g in gates.split_whitespace() {
        let ok = tree_matches
            || canon_matches
            || match (fp_of_block(g), fp_head(g)) {
                (Some(claimed), Some(here)) => claimed == here,
                _ => false,
            };
        if ok {
            union(&mut out, std::iter::once(g));
        }
    }
    out
}

/// Everything one invocation accumulates while judging notes, so the same
/// loop serves the object-keyed candidates and the fingerprint-keyed ones.
struct Judge<'a> {
    root: PathBuf,
    head_tree: String,
    signers: &'a Path,
    principal: Option<&'a str>,
    require_platform: Option<&'a str>,
    anywhere: &'a [String],
    spec: Option<Spec>,
    fp_memo: Vec<(String, Option<String>)>,
    canon_memo: Option<Option<String>>,
    canon_used: bool,
    version_memo: Option<Option<String>>,
    version_used: bool,
    warnings: Vec<String>,
    covered: Vec<String>,
    trail: Vec<String>,
    seen_notes: Vec<String>,
    seen_blocks: Vec<u64>,
    verified_under: Vec<String>,
    verifications: usize,
    exhausted: bool,
    tried: bool,
}

impl Judge<'_> {
    /// The fingerprint of `gate` on the checked-out tree, computed once.
    fn fp_head(&mut self, gate: &str) -> Option<String> {
        if let Some((_, fp)) = self.fp_memo.iter().find(|(g, _)| g == gate) {
            return fp.clone();
        }
        let fp = self
            .spec
            .as_ref()
            .and_then(|s| fingerprint(&self.root, &self.head_tree, s, gate).ok());
        self.fp_memo.push((gate.to_string(), fp.clone()));
        fp
    }

    /// The canonical fingerprint of the checked-out tree, computed once; `None`
    /// when the repository opted out (`set planExempt off`) or git failed.
    fn canon_here(&mut self) -> Option<String> {
        if let Some(c) = &self.canon_memo {
            return c.clone();
        }
        let c = match plan_exempt(&self.root, &self.head_tree) {
            how @ (PlanExempt::Off | PlanExempt::OffByAmontConf) => {
                push_reason(
                    &mut self.trail,
                    "planExempt is off here; canonical trees are not used".into(),
                );
                if how == PlanExempt::OffByAmontConf {
                    push_reason(&mut self.trail, DEPRECATED_OPT_OUT.into());
                    union(&mut self.warnings, std::iter::once(DEPRECATED_OPT_OUT));
                }
                None
            }
            PlanExempt::Unreadable => {
                push_reason(
                    &mut self.trail,
                    "cannot read amont.conf or greensummit-inputs; canonical trees are not used"
                        .into(),
                );
                None
            }
            PlanExempt::On => {
                let c = canon(&self.root, &self.head_tree).ok();
                if c.is_none() {
                    push_reason(
                        &mut self.trail,
                        "cannot compute the canonical tree; canonical trees are not used".into(),
                    );
                }
                c
            }
        };
        self.canon_memo = Some(c.clone());
        c
    }

    /// The version form of the checked-out tree, computed once. `None` unless
    /// the spec is valid and names `@version-exempt` and the canonical route is
    /// open; or when the tree has no form.
    fn version_here(&mut self) -> Option<String> {
        if let Some(v) = &self.version_memo {
            return v.clone();
        }
        let usable = self
            .spec
            .as_ref()
            .is_some_and(|s| !s.version_exempt.is_empty());
        let v = if usable && self.canon_here().is_some() {
            let spec = self.spec.as_ref().expect("usable implies a spec");
            match version_form(&self.root, &self.head_tree, spec) {
                Ok(form) => Some(form),
                Err(why) => {
                    push_reason(
                        &mut self.trail,
                        format!("no version form here ({why}); the version route is not used"),
                    );
                    None
                }
            }
        } else {
            None
        };
        self.version_memo = Some(v.clone());
        v
    }

    /// Judge every block of the note on `object` in `notes_ref`, which holds
    /// notes of the `names` set and of no other: a block is checked under that
    /// set's header, namespace and (through the key it was found by) domain.
    /// Says whether the ref has a note for `object` at all, judged now, before,
    /// or unreadable: the caller looks further only on `NoNote`.
    fn judge(&mut self, names: &Names, notes_ref: &str, object: &str, at: &str) -> Lookup {
        let Some(listing) =
            git::stdout_in(&self.root, &["notes", "--ref", notes_ref, "list", object])
        else {
            return Lookup::NoNote;
        };
        if self.exhausted {
            return Lookup::Found;
        }
        let note_oid = listing.split_whitespace().next().unwrap_or("").to_string();
        if self.seen_notes.contains(&note_oid) {
            return Lookup::Found;
        }
        self.seen_notes.push(note_oid);
        let Some(body) = git::stdout_in(&self.root, &["notes", "--ref", notes_ref, "show", object])
        else {
            // Listed but unreadable (a missing blob, say): a note is there, so
            // nothing else is read for this object.
            push_reason(
                &mut self.trail,
                format!("cannot read the note on {at} in refs/notes/{notes_ref}"),
            );
            return Lookup::Found;
        };
        self.tried = true;

        // LF only, the whole note: `verify.sh` applies the same test before
        // any tool sees the bytes, because some awks drop carriage returns.
        if body.contains('\r') {
            push_reason(
                &mut self.trail,
                format!("note on {at} contains carriage returns; the format is LF-only"),
            );
            return Lookup::Found;
        }

        let (blocks, truncated) = split_blocks(&body);
        if truncated {
            push_reason(
                &mut self.trail,
                format!("note on {at} has more than {MAX_BLOCKS} blocks; the rest were ignored"),
            );
        }
        if blocks.is_empty() {
            push_reason(
                &mut self.trail,
                format!("note on {at} carries no signature block"),
            );
            return Lookup::Found;
        }
        let several = blocks.len() > 1;
        for (i, block) in blocks.iter().enumerate() {
            let where_ = if several {
                format!("{at} block {}", i + 1)
            } else {
                at.to_string()
            };
            let payload = &block.payload;
            if payload.split('\n').next() != Some(names.format) {
                push_reason(
                    &mut self.trail,
                    format!(
                        "note on {where_} is not {} — a newer or an older producer wrote it",
                        names.format
                    ),
                );
                continue;
            }
            let (Some(tree), Some(gates), Some(ran_on)) = (
                field(payload, "tree"),
                field(payload, "gates"),
                field(payload, "platform"),
            ) else {
                push_reason(
                    &mut self.trail,
                    format!("note on {where_} is missing a required field"),
                );
                continue;
            };
            if gates.is_empty() {
                push_reason(
                    &mut self.trail,
                    "attestation lists no gates — a signed way of saying nothing".into(),
                );
                continue;
            }
            // The same block reached through another key has the same
            // verdict: its content and HEAD are all that decide it.
            let mut h = std::collections::hash_map::DefaultHasher::new();
            block.payload.hash(&mut h);
            block.signature.hash(&mut h);
            let bh = h.finish();
            if self.seen_blocks.contains(&bh) {
                continue;
            }
            self.seen_blocks.push(bh);
            if self.verifications >= MAX_VERIFICATIONS {
                push_reason(
                    &mut self.trail,
                    format!("the budget of {MAX_VERIFICATIONS} signature verifications is spent; remaining candidates were not read"),
                );
                self.exhausted = true;
                return Lookup::Found;
            }
            self.verifications += 1;
            // Signature BEFORE anything the block's claims could buy it: the
            // `anywhere` list and the input fingerprints may only admit gates
            // from a block that actually verified.
            let signer = match crate::sign::verify(
                names.namespace,
                payload,
                &block.signature,
                self.signers,
                self.principal,
            ) {
                Ok(signer) => signer,
                Err(why) => {
                    push_reason(&mut self.trail, format!("note on {where_}: {why}"));
                    continue;
                }
            };
            // The uniform rule, per gate: the tree is the checked-out tree,
            // or the block's fingerprint for that gate is the one computed
            // here.
            let tree_matches = tree == self.head_tree;
            // The canonical tree, for a block of another tree that claims
            // one: asked of the checked-out tree, so a block filed under
            // several keys is judged the same wherever it is first met.
            let canon_matches = !tree_matches
                && match (
                    canon_claim(payload),
                    canon_claim(payload).and_then(|_| self.canon_here()),
                ) {
                    (Some(claimed), Some(here)) => claimed == here,
                    _ => false,
                };
            let mut kept = covered_gates(
                tree_matches,
                canon_matches,
                gates,
                |g| input_fp(payload, g),
                |g| self.fp_head(g),
            );
            // The version route: only for a gate the checked tree's own spec
            // names, and only when the block's form is this tree's form.
            let before_version = kept.len();
            if !tree_matches && !canon_matches {
                if let Some(claimed) = version_claim(payload) {
                    if self.version_here().as_deref() == Some(claimed) {
                        let exempt = self.spec.as_ref().map(|s| s.version_exempt.clone());
                        for g in gates.split_whitespace() {
                            let named = exempt.as_ref().is_some_and(|e| e.iter().any(|x| x == g));
                            if named && !kept.iter().any(|k| k == g) {
                                kept.push(g.to_string());
                            }
                        }
                    }
                }
            }
            if kept.is_empty() {
                push_reason(
                    &mut self.trail,
                    format!(
                        "attested tree {tree} is not the checked-out tree {} and neither its canonical tree nor an input fingerprint of {where_} matches",
                        self.head_tree
                    ),
                );
                continue;
            }
            // The version route only adds what the others left, so its gates
            // are the tail of `kept`.
            let (first, by_version) = kept.split_at(before_version);
            let first_route = if tree_matches {
                Route::Tree
            } else if canon_matches {
                Route::CanonicalTree
            } else {
                Route::InputFingerprint
            };
            let routes = [(first_route, first), (Route::VersionForm, by_version)]
                .into_iter()
                .filter(|(_, gates)| !gates.is_empty());
            let verified_under = names.namespace;
            // A pass is a pass ON SOMETHING: a macOS `cargo test` is no
            // evidence about the Windows leg of a matrix.
            if platform_matches(self.require_platform, ran_on) {
                union(&mut self.covered, kept.iter().map(String::as_str));
                union(&mut self.verified_under, std::iter::once(verified_under));
                self.canon_used |= canon_matches;
                self.version_used |= !by_version.is_empty();
                for (route, gates) in routes {
                    let line = route.covered_line(&signer, ran_on, &gates.join(" "));
                    push_route_reason(&mut self.trail, route, line);
                }
                continue;
            }
            let want = self.require_platform.unwrap_or("any");
            for (route, gates) in routes {
                let accepted: Vec<&str> = gates
                    .iter()
                    .map(String::as_str)
                    .filter(|g| self.anywhere.iter().any(|a| a == g))
                    .collect();
                union(&mut self.covered, accepted.iter().copied());
                if !accepted.is_empty() {
                    union(&mut self.verified_under, std::iter::once(verified_under));
                }
                self.canon_used |= route == Route::CanonicalTree && !accepted.is_empty();
                self.version_used |= route == Route::VersionForm && !accepted.is_empty();
                let tag = route.tag(&gates.join(" "));
                let mut reason =
                    format!("attested on {ran_on} by {signer}{tag}, this leg is {want}");
                if !accepted.is_empty() {
                    reason.push_str("; accepted anywhere: ");
                    reason.push_str(&accepted.join(" "));
                }
                push_route_reason(&mut self.trail, route, reason);
            }
        }
        Lookup::Found
    }
}

/// The spec at the checked-out tree, or the reason there is none to use.
fn load_spec(root: &Path, head_tree: &str, trail: &mut Vec<String>) -> Option<Spec> {
    match crate::spec::at(root, head_tree) {
        Ok(found) => found.map(|(_, spec)| spec),
        Err(AtError::Ambiguous) => {
            push_reason(
                trail,
                format!(
                    "both {} and {} exist; input fingerprints disabled",
                    SPEC_PATHS[0], SPEC_PATHS[1]
                ),
            );
            None
        }
        Err(AtError::Unreadable(path)) => {
            push_reason(
                trail,
                format!("cannot read {path} from HEAD's tree; input fingerprints disabled"),
            );
            None
        }
        Err(AtError::Invalid(path, why)) => {
            push_reason(trail, format!("{path} {why}; input fingerprints disabled"));
            None
        }
        Err(AtError::Unlisted) => {
            push_reason(
                trail,
                "cannot list HEAD's tree; input fingerprints disabled".into(),
            );
            None
        }
    }
}

/// The whole decision, trail included.
///
/// `principal` of `None` means "whoever the signature says, if that key is in
/// the file"; `Some` narrows it to one identity. `require_platform` of `None`
/// means the caller has stated this suite's result does not depend on where
/// it ran. `anywhere` names gates the caller accepts from any platform — its
/// committed statement that THOSE checks cannot depend on where they ran — and
/// only ever admits gates from a block whose signature verified.
pub fn evaluate(
    dir: &Path,
    signers: &Path,
    principal: Option<&str>,
    require_platform: Option<&str>,
    anywhere: &[String],
    include_local: bool,
) -> Verdict {
    let mut trail = Vec::new();
    let mut loud = Vec::new();

    if !signers.is_file() {
        return Verdict::nothing(format!("{} does not exist", signers.display()));
    }

    // The repository first, as verify.sh does: outside one there is nothing
    // to sync, and `notes=` stays empty.
    let Some(root) = git::stdout_in(dir, &["rev-parse", "--show-toplevel"]).map(PathBuf::from)
    else {
        push_reason(&mut trail, "not a git repository".into());
        return Verdict {
            gates: Vec::new(),
            trail,
            notes: None,
            verified_under: Vec::new(),
            loud,
            warnings: Vec::new(),
        };
    };

    // A ref origin does not have is `Deleted` (nothing judged, nothing
    // lost), never "unreachable".
    let synced = sync_mirrors_of(&root, &SUMMIT);
    let summit = (synced.notes, synced.inputs);
    loud.extend(synced.loud);
    let notes = Some(summit);
    let names = &SUMMIT;
    let (notes_mirror, inputs_mirror) = summit;
    for (r, st) in [
        (names.notes_ref, notes_mirror),
        (names.inputs_ref, inputs_mirror),
    ] {
        if let Some(why) = state_reason(r, st) {
            push_reason(&mut trail, why);
        }
        if let Some(why) = lock_reason(&root, r) {
            push_reason(&mut trail, why);
        }
    }
    if !include_local {
        for r in [names.notes_ref, names.inputs_ref] {
            let local = format!("refs/notes/{LOCAL_PREFIX}{r}");
            // A ref that holds notes: `git notes remove` of the last one
            // leaves the ref behind, and that is nothing to report.
            if git::stdout_in(
                &root,
                &["notes", "--ref", &format!("{LOCAL_PREFIX}{r}"), "list"],
            )
            .is_some()
            {
                push_reason(
                    &mut trail,
                    format!("{local} holds unpushed blocks, ignored without --include-local"),
                );
            }
        }
    }
    // The refs each lookup reads, in order: the mirror, then the unpushed.
    let refs = |mirror: &str, st: Mirror| -> Vec<String> {
        let mut v = Vec::new();
        if st.judged() {
            v.push(mirror.to_string());
        }
        if include_local {
            v.push(format!("{LOCAL_PREFIX}{mirror}"));
        }
        v
    };
    let refs_main = refs(names.notes_ref, notes_mirror);
    let refs_inputs = refs(names.inputs_ref, inputs_mirror);

    let Some(head_tree) = git::stdout_in(&root, &["rev-parse", "HEAD^{tree}"]) else {
        push_reason(
            &mut trail,
            "cannot resolve HEAD^{tree} — not a git repository?".into(),
        );
        return Verdict {
            gates: Vec::new(),
            trail,
            notes,
            verified_under: Vec::new(),
            loud,
            warnings: Vec::new(),
        };
    };

    let spec = load_spec(&root, &head_tree, &mut trail);
    let mut judge = Judge {
        root,
        head_tree: head_tree.clone(),
        signers,
        principal,
        require_platform,
        anywhere,
        spec,
        fp_memo: Vec::new(),
        canon_memo: None,
        canon_used: false,
        version_memo: None,
        version_used: false,
        warnings: Vec::new(),
        covered: Vec::new(),
        trail,
        seen_notes: Vec::new(),
        seen_blocks: Vec::new(),
        verified_under: Vec::new(),
        verifications: 0,
        exhausted: false,
        tried: false,
    };

    // The TREE first: it is what the signature covers, so it is the only key
    // that survives a squash-merge, an amend or a rebase. HEAD and HEAD^2
    // follow for notes written by a producer that keyed by commit only —
    // HEAD^2 because a PR checkout is a merge commit git made a moment ago,
    // whose second parent is the pushed tip that carries the note.
    //
    for candidate in [head_tree.as_str(), "HEAD", "HEAD^2"] {
        let Some(object) = git::stdout_in(
            &judge.root,
            &["rev-parse", "--verify", "--quiet", candidate],
        ) else {
            continue;
        };
        for r in &refs_main {
            judge.judge(names, r, &object, &label(r, candidate));
        }
    }

    // Then, lazily, the fingerprint-keyed notes: only for gates the spec
    // declares and nothing above covered. Each costs a few git processes and
    // one notes lookup; the common case (the tree matched) costs nothing.
    // The key comes from the gate's fingerprint and is read in the inputs ref.
    let spec_gates: Vec<String> = judge
        .spec
        .as_ref()
        .map(|s| s.gates.iter().map(|(g, _)| g.clone()).collect())
        .unwrap_or_default();
    for gate in spec_gates {
        if judge.exhausted || judge.covered.contains(&gate) {
            continue;
        }
        let Some(fp) = judge.fp_head(&gate) else {
            push_reason(
                &mut judge.trail,
                format!("gate {gate}: no fingerprint here (a declared path does not exist in this tree)"),
            );
            continue;
        };
        let at = format!("input {gate} {}", &fp[..12]);
        let Ok(k) = key_in(&judge.root, names, &gate, &fp) else {
            continue;
        };
        for r in &refs_inputs {
            judge.judge(names, r, &k, &label(r, &at));
        }
    }

    // Last, the canonical-tree key: one more note lookup, for a block signed
    // on another tree whose canonical form is this one's.
    if !judge.exhausted {
        if let Some(c) = judge.canon_here() {
            let at = format!("canon {}", &c[..12]);
            if let Ok(k) = canon_key_in(&judge.root, names, &c) {
                let mut found = false;
                for r in &refs_inputs {
                    found |= Lookup::Found == judge.judge(names, r, &k, &label(r, &at));
                }
                if found && judge.canon_used {
                    push_reason(&mut judge.trail, format!("canonical tree {c}, key {k}"));
                }
            }
        }
    }

    // And the version-form key, for a block signed on a tree that differs from
    // this one only in its version: after `Kc`, inside the same budget.
    if !judge.exhausted {
        if let Some(v) = judge.version_here() {
            let at = format!("version {}", &v[..12]);
            if let Ok(k) = version_key(&judge.root, &v) {
                let mut found = false;
                for r in &refs_inputs {
                    found |= Lookup::Found == judge.judge(names, r, &k, &label(r, &at));
                }
                if found && judge.version_used {
                    push_reason(&mut judge.trail, format!("version form {v}, key {k}"));
                }
            }
        }
    }

    if !judge.tried {
        push_reason(
            &mut judge.trail,
            format!("no attestation found for tree {head_tree}"),
        );
    }
    Verdict {
        gates: judge.covered,
        trail: judge.trail,
        notes,
        verified_under: judge.verified_under,
        loud,
        warnings: judge.warnings,
    }
}

/// How a note is named in the trail: unpushed blocks say so.
fn label(notes_ref: &str, at: &str) -> String {
    if notes_ref.starts_with(LOCAL_PREFIX) {
        format!("{at} (unpushed)")
    } else {
        at.to_string()
    }
}
