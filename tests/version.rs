//! The version route end to end (SPEC.md, "Version form"): a block signed on
//! a tree whose only difference from the checked-out one is a version bump
//! covers a `@version-exempt` gate, through real `ssh-keygen` keys and the
//! verifier's entry point. Also: a block of an older signer, with no
//! `canon-version` line, covers nothing by version.

use std::path::{Path, PathBuf};
use std::process::Command;

use greensummit::produce::attestation;
use greensummit::verify::evaluate;

const PLATFORM: &str = "x86_64-linux";

fn run(dir: &Path, program: &str, args: &[&str]) -> String {
    let out = Command::new(program)
        .current_dir(dir)
        .args(args)
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{program} {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn git(dir: &Path, args: &[&str]) -> String {
    let mut full = vec!["-c", "user.name=t", "-c", "user.email=t@t"];
    full.extend_from_slice(args);
    run(dir, "git", &full)
}

struct Fixture {
    dir: PathBuf,
}

const SPEC: &str = "@version-exempt test\n";

fn manifest(version: &str) -> String {
    format!("[package]\nname = \"demo\"\nversion = \"{version}\"\n")
}

fn lock(version: &str) -> String {
    format!("[[package]]\nname = \"demo\"\nversion = \"{version}\"\n")
}

impl Fixture {
    fn new(name: &str) -> Fixture {
        let dir =
            std::env::temp_dir().join(format!("greensummit-version-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir); // a leftover of an earlier run; absent is the normal case
        std::fs::create_dir_all(dir.join(".github")).unwrap();
        run(
            &dir,
            "ssh-keygen",
            &["-q", "-t", "ed25519", "-N", "", "-f", "key"],
        );
        let public = std::fs::read_to_string(dir.join("key.pub")).unwrap();
        std::fs::write(
            dir.join("allowed_signers"),
            format!("ci@example.org namespaces=\"greensummit\" {public}"),
        )
        .unwrap();
        run(&dir, "git", &["init", "-q", "--template="]);
        let f = Fixture { dir };
        f.write(".github/greensummit-inputs", SPEC);
        f.write("Cargo.toml", &manifest("1.0.0"));
        f.write("Cargo.lock", &lock("1.0.0"));
        f.write("CHANGELOG.md", "# Changelog\n");
        f.write("src.txt", "code\n");
        f.commit("init");
        f
    }

    fn write(&self, path: &str, body: &str) {
        std::fs::write(self.dir.join(path), body).unwrap();
    }

    fn commit(&self, message: &str) {
        git(
            &self.dir,
            &[
                "add",
                "-A",
                "--",
                ".github",
                "Cargo.toml",
                "Cargo.lock",
                "CHANGELOG.md",
                "src.txt",
            ],
        );
        git(&self.dir, &["commit", "-qm", message]);
    }

    fn tree(&self) -> String {
        git(&self.dir, &["rev-parse", "HEAD^{tree}"])
    }

    /// Sign the HEAD tree for gate `test`, file it under every key the
    /// producer names in the inputs ref, and say whether the payload carries
    /// a `canon-version` line.
    fn attest(&self) -> bool {
        self.attest_with(|payload| payload.to_string())
    }

    /// `attest`, the block written the way an older signer would have: no
    /// `canon-version` line.
    fn attest_as_older_signer(&self) -> bool {
        self.attest_with(|payload| {
            payload
                .lines()
                .filter(|l| !l.starts_with("canon-version "))
                .map(|l| format!("{l}\n"))
                .collect()
        })
    }

    /// `attest`, with the payload rewritten by `edit` before it is signed.
    fn attest_with(&self, edit: impl Fn(&str) -> String) -> bool {
        self.attest_with_tree(&self.tree(), &[], edit)
    }

    fn attest_with_tree(
        &self,
        tree: &str,
        extra_keys: &[String],
        edit: impl Fn(&str) -> String,
    ) -> bool {
        self.attest_gates("test", tree, extra_keys, edit)
    }

    /// `attest_with_tree`, for the space-separated `gates`.
    fn attest_gates(
        &self,
        gates: &str,
        tree: &str,
        extra_keys: &[String],
        edit: impl Fn(&str) -> String,
    ) -> bool {
        let mut log = Vec::new();
        let att = attestation(&self.dir, tree, gates, PLATFORM, "t", &mut log);
        let payload = edit(&att.payload);
        let carries = payload.contains("\ncanon-version ");
        std::fs::write(self.dir.join("payload"), &payload).unwrap();
        let _ = std::fs::remove_file(self.dir.join("payload.sig")); // absent on the first call
        run(
            &self.dir,
            "ssh-keygen",
            &["-Y", "sign", "-n", "greensummit", "-f", "key", "payload"],
        );
        let sig = std::fs::read_to_string(self.dir.join("payload.sig")).unwrap();
        let block = format!("{}\n\n{}", payload.trim_end(), sig.trim_end());
        for k in att.input_keys.iter().chain(extra_keys) {
            git(
                &self.dir,
                &[
                    "notes",
                    "--ref",
                    "greensummit-inputs",
                    "append",
                    "-m",
                    &block,
                    k,
                ],
            );
        }
        carries
    }

    fn verdict(&self) -> (Vec<String>, String) {
        self.verdict_on(PLATFORM, &[])
    }

    /// The verdict of a leg on `platform`, accepting `anywhere`'s gates from any other.
    fn verdict_on(&self, platform: &str, anywhere: &[String]) -> (Vec<String>, String) {
        let v = evaluate(
            &self.dir,
            &self.dir.join("allowed_signers"),
            None,
            Some(platform),
            anywhere,
            false,
        );
        (v.gates, v.trail.join("\n"))
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir); // temp dir cleanup; a leftover is harmless
    }
}

fn bump(f: &Fixture, to: &str) {
    f.write("Cargo.toml", &manifest(to));
    f.write("Cargo.lock", &lock(to));
    f.write("CHANGELOG.md", &format!("# Changelog\n\n## {to}\n"));
}

#[test]
fn a_version_bump_is_covered_by_version_form() {
    let f = Fixture::new("bump");
    assert!(f.attest(), "the signer writes canon-version");
    bump(&f, "1.1.0");
    f.commit("bump");
    let (gates, trail) = f.verdict();
    assert_eq!(gates, ["test"], "{trail}");
    assert!(trail.contains("(by version form: test)"), "{trail}");
    assert!(trail.contains("version form "), "{trail}");
}

#[test]
fn a_change_outside_the_version_fields_is_not_covered() {
    let f = Fixture::new("outside");
    assert!(f.attest());
    bump(&f, "1.1.0");
    f.write("src.txt", "other code\n");
    f.commit("bump and code");
    let (gates, trail) = f.verdict();
    assert!(gates.is_empty(), "{trail}");
}

#[test]
fn a_version_form_block_of_another_platform_is_accepted_anywhere_only_when_named() {
    let f = Fixture::new("anywhere");
    assert!(f.attest());
    bump(&f, "1.1.0");
    f.commit("bump");
    let (gates, trail) = f.verdict_on("aarch64-macos", &[]);
    assert!(gates.is_empty(), "{trail}");
    let (gates, trail) = f.verdict_on("aarch64-macos", &["test".to_string()]);
    assert_eq!(gates, ["test"], "{trail}");
    assert!(trail.contains("version form "), "{trail}");
    assert!(trail.contains(", key "), "{trail}");
}

#[test]
fn a_half_bump_is_not_covered() {
    let f = Fixture::new("half");
    assert!(f.attest());
    f.write("Cargo.toml", &manifest("1.1.0"));
    f.commit("half bump");
    let (gates, trail) = f.verdict();
    assert!(gates.is_empty(), "{trail}");
    assert!(trail.contains("no version form here"), "{trail}");
}

#[test]
fn a_block_from_an_older_signer_covers_nothing_by_version() {
    let f = Fixture::new("oldsigner");
    assert!(
        !f.attest_as_older_signer(),
        "an older signer writes no canon-version"
    );
    bump(&f, "1.1.0");
    f.commit("bump");
    let (gates, trail) = f.verdict();
    assert!(gates.is_empty(), "{trail}");
    assert!(!trail.contains("by version form"), "{trail}");
}

#[test]
fn a_gate_the_spec_does_not_exempt_is_not_covered() {
    let f = Fixture::new("notnamed");
    // The spec names `lint` from the start: the signed gate is `test`.
    f.write(".github/greensummit-inputs", "@version-exempt lint\n");
    f.commit("exempt another gate");
    assert!(f.attest());
    bump(&f, "1.1.0");
    f.commit("bump");
    let (gates, trail) = f.verdict();
    assert!(gates.is_empty(), "{trail}");
}

/// Sign the first tree with a `canon-version` equal to the form of the
/// bumped tree the verifier then checks, filed under that form's own key so
/// the verifier can reach it; `spec` is the bumped tree's spec.
fn bumped_with_a_reachable_claim(name: &str, spec: &str) -> (Vec<String>, String) {
    let f = Fixture::new(name);
    let parsed = greensummit::spec::parse_spec(spec.as_bytes()).unwrap();
    let signed_tree = f.tree();
    bump(&f, "1.1.0");
    f.write(".github/greensummit-inputs", spec);
    f.commit("bump, new spec");
    let here = greensummit::fingerprint::version_form(&f.dir, &f.tree(), &parsed)
        .expect("the bumped tree has a form, were the route open");
    let reach = greensummit::fingerprint::version_key(&f.dir, &here).unwrap();
    f.attest_with_tree(&signed_tree, &[reach], |p| {
        p.lines()
            .map(|l| {
                if l.starts_with("canon-version ") {
                    format!("canon-version {here}\n")
                } else {
                    format!("{l}\n")
                }
            })
            .collect()
    });
    f.verdict()
}

#[test]
fn a_claim_the_verifier_can_reach_covers_a_named_gate_by_version() {
    // The control of the next test: the same block, reachable, route open.
    let (gates, trail) = bumped_with_a_reachable_claim("control", "@version-exempt test\n");
    assert_eq!(gates, vec!["test".to_string()], "{trail}");
    assert!(trail.contains("(by version form: test)"), "{trail}");
}

#[test]
fn a_verifier_tree_that_opted_out_ignores_a_signed_canon_version() {
    let (gates, trail) =
        bumped_with_a_reachable_claim("verifieroptout", "@version-exempt test\n@plan-exempt off\n");
    assert!(gates.is_empty(), "{trail}");
    assert!(!trail.contains("by version form"), "{trail}");
    assert!(trail.contains("planExempt is off here"), "{trail}");
}

/// A block for `lint test`, `lint` declared and unchanged, both
/// version-exempt, checked on a bumped tree: one block, two routes.
fn mixed(name: &str) -> Fixture {
    let f = Fixture::new(name);
    f.write(
        ".github/greensummit-inputs",
        "lint src.txt\n@version-exempt lint test\n",
    );
    f.commit("declare lint");
    assert!(f.attest_gates("lint test", &f.tree(), &[], |p| p.to_string()));
    bump(&f, "1.1.0");
    f.commit("bump");
    f
}

fn signer_lines(trail: &str) -> Vec<&str> {
    trail
        .lines()
        .filter(|l| l.starts_with("covered by ") || l.starts_with("attested on "))
        .collect()
}

#[test]
fn a_mixed_block_gets_one_line_per_route() {
    let f = mixed("mixed");
    let (gates, trail) = f.verdict();
    assert_eq!(gates, ["lint", "test"], "{trail}");
    assert_eq!(
        signer_lines(&trail),
        [
            "covered by ci@example.org on x86_64-linux (by input fingerprint: lint)",
            "covered by ci@example.org on x86_64-linux (by version form: test)",
        ],
        "{trail}"
    );
}

#[test]
fn two_mixed_blocks_alike_are_reported_once() {
    let f = Fixture::new("mixedtwice");
    f.write(
        ".github/greensummit-inputs",
        "lint src.txt\n@version-exempt lint test\n",
    );
    f.commit("declare lint");
    for producer in ["greengate one", "greengate two"] {
        f.attest_gates("lint test", &f.tree(), &[], |p| {
            p.replace("greengate t", producer)
        });
    }
    bump(&f, "1.1.0");
    f.commit("bump");
    let (gates, trail) = f.verdict();
    assert_eq!(gates, ["lint", "test"], "{trail}");
    assert_eq!(signer_lines(&trail).len(), 2, "{trail}");
}

#[test]
fn a_mixed_block_of_another_platform_accepts_per_route() {
    let f = mixed("mixedforeign");
    let (gates, trail) = f.verdict_on("aarch64-macos", &["test".to_string()]);
    assert_eq!(gates, ["test"], "{trail}");
    assert_eq!(
        signer_lines(&trail),
        [
            "attested on x86_64-linux by ci@example.org (by input fingerprint: lint), this leg is aarch64-macos",
            "attested on x86_64-linux by ci@example.org (by version form: test), this leg is aarch64-macos; accepted anywhere: test",
        ],
        "{trail}"
    );
    assert!(trail.contains(", key "), "{trail}");
}

#[test]
fn the_version_key_is_not_named_when_no_version_form_gate_counted() {
    let f = mixed("mixedlint");
    let (gates, trail) = f.verdict_on("aarch64-macos", &["lint".to_string()]);
    assert_eq!(gates, ["lint"], "{trail}");
    assert!(!trail.contains(", key "), "{trail}");
}

#[test]
fn a_malformed_manifest_below_the_root_is_named() {
    let f = Fixture::new("badmanifest");
    assert!(f.attest());
    bump(&f, "1.1.0");
    std::fs::create_dir_all(f.dir.join("fixtures/bad")).unwrap();
    f.write("fixtures/bad/Cargo.toml", "[package\n");
    git(&f.dir, &["add", "--", "fixtures/bad/Cargo.toml"]);
    f.commit("bump and a malformed manifest");
    let spec = greensummit::spec::parse_spec(SPEC.as_bytes()).unwrap();
    match greensummit::fingerprint::version_form(&f.dir, &f.tree(), &spec) {
        Err(greensummit::fingerprint::Error::UnreadableManifest { path, .. }) => {
            assert_eq!(path, "fixtures/bad/Cargo.toml")
        }
        other => panic!("{other:?}"),
    }
    let (gates, trail) = f.verdict();
    assert!(gates.is_empty(), "{trail}");
    assert!(
        trail.contains("no version form here (the manifest fixtures/bad/Cargo.toml cannot be read"),
        "{trail}"
    );
}
