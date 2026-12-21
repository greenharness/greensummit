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
    /// a `canon-version` line. `strip` removes that line before signing, the
    /// way an older signer would have written the block.
    fn attest(&self, strip: bool) -> bool {
        self.attest_with(|payload| {
            if strip {
                payload
                    .lines()
                    .filter(|l| !l.starts_with("canon-version "))
                    .map(|l| format!("{l}\n"))
                    .collect()
            } else {
                payload.to_string()
            }
        })
    }

    /// `attest`, with the payload rewritten by `edit` before it is signed.
    fn attest_with(&self, edit: impl Fn(&str) -> String) -> bool {
        self.attest_with_tree(&self.tree(), edit)
    }

    fn attest_with_tree(&self, tree: &str, edit: impl Fn(&str) -> String) -> bool {
        let mut log = Vec::new();
        let att = attestation(&self.dir, tree, "test", PLATFORM, "t", &mut log);
        let carries = att.payload.contains("\ncanon-version ");
        let payload = edit(&att.payload);
        std::fs::write(self.dir.join("payload"), &payload).unwrap();
        let _ = std::fs::remove_file(self.dir.join("payload.sig")); // absent on the first call
        run(
            &self.dir,
            "ssh-keygen",
            &["-Y", "sign", "-n", "greensummit", "-f", "key", "payload"],
        );
        let sig = std::fs::read_to_string(self.dir.join("payload.sig")).unwrap();
        let block = format!("{}\n\n{}", payload.trim_end(), sig.trim_end());
        for k in &att.input_keys {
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
        let v = evaluate(
            &self.dir,
            &self.dir.join("allowed_signers"),
            None,
            Some(PLATFORM),
            &[],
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
    assert!(f.attest(false), "the signer writes canon-version");
    bump(&f, "1.1.0");
    f.commit("bump");
    let (gates, trail) = f.verdict();
    assert_eq!(gates, ["test"], "{trail}");
    assert!(trail.contains("(by version form)"), "{trail}");
}

#[test]
fn a_change_outside_the_version_fields_is_not_covered() {
    let f = Fixture::new("outside");
    assert!(f.attest(false));
    bump(&f, "1.1.0");
    f.write("src.txt", "other code\n");
    f.commit("bump and code");
    let (gates, trail) = f.verdict();
    assert!(gates.is_empty(), "{trail}");
}

#[test]
fn a_half_bump_is_not_covered() {
    let f = Fixture::new("half");
    assert!(f.attest(false));
    f.write("Cargo.toml", &manifest("1.1.0"));
    f.commit("half bump");
    let (gates, trail) = f.verdict();
    assert!(gates.is_empty(), "{trail}");
}

#[test]
fn a_block_from_an_older_signer_covers_nothing_by_version() {
    let f = Fixture::new("oldsigner");
    f.attest(true);
    bump(&f, "1.1.0");
    f.commit("bump");
    let (gates, trail) = f.verdict();
    assert!(gates.is_empty(), "{trail}");
    assert!(!trail.contains("(by version form)"), "{trail}");
}

#[test]
fn a_gate_the_spec_does_not_exempt_is_not_covered() {
    let f = Fixture::new("notnamed");
    // The spec names `lint` from the start: the signed gate is `test`.
    f.write(".github/greensummit-inputs", "@version-exempt lint\n");
    f.commit("exempt another gate");
    assert!(f.attest(false));
    bump(&f, "1.1.0");
    f.commit("bump");
    let (gates, trail) = f.verdict();
    assert!(gates.is_empty(), "{trail}");
}

#[test]
fn a_verifier_tree_that_opted_out_ignores_a_signed_canon_version() {
    let f = Fixture::new("verifieroptout");
    // The tree the verifier will check: bumped, and opted out of the canonical route.
    let spec = "@version-exempt test\n@plan-exempt off\n";
    let spec_parsed = greensummit::spec::parse_spec(spec.as_bytes()).unwrap();
    let signed_tree = f.tree();
    bump(&f, "1.1.0");
    f.write(".github/greensummit-inputs", spec);
    f.commit("bump and opt out");
    let here = greensummit::fingerprint::version_form(&f.dir, &f.tree(), &spec_parsed)
        .expect("the opted-out tree still has a form, were the route open");
    // Sign a block, on the first tree, whose canon-version is that very form:
    // only the closed canonical route can refuse it.
    let att = attestation(&f.dir, &signed_tree, "test", PLATFORM, "t", &mut Vec::new());
    assert!(att.payload.contains("\ncanon-version "));
    f.attest_with_tree(&signed_tree, |p| {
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
    let (gates, trail) = f.verdict();
    assert!(gates.is_empty(), "{trail}");
}
