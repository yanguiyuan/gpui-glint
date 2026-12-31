use glint_review::diff_collector::collect_diffs;
use glint_review::engine::{CompiledRuleSet, dispatch_rules_for_file, run_pattern_rules};
use glint_review::model::{DiffFilterMode, ReviewFinding, ReviewRule, ReviewTarget, RuleEngine, RuleScope, Severity};
use glint_review::rule_parser::builtin_rules;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

fn realistic_ruleset() -> Vec<ReviewRule> {
    let mut rules = builtin_rules();
    let extras = [
        ("custom/no-todo", "禁止 TODO", r"//\s*TODO\b", None, vec!["rust", "typescript"]),
        ("custom/no-println", "避免 println!", r"\bprintln!\(", Some(r"//\s*allow-println"), vec!["rust"]),
        ("custom/no-eprintln", "避免 eprintln!", r"\beprintln!\(", None, vec!["rust"]),
        ("custom/no-panic", "避免 panic!", r"\bpanic!\(", None, vec!["rust"]),
        ("custom/no-unimplemented", "避免 unimplemented!", r"\bunimplemented!\(", None, vec!["rust"]),
        ("custom/no-expect", "检查 expect()", r"\.expect\(", None, vec!["rust"]),
        ("custom/no-unsafe", "检查 unsafe", r"\bunsafe\b", None, vec!["rust"]),
        ("custom/no-transmute", "禁止 transmute", r"transmute", None, vec!["rust"]),
        ("custom/no-sleep", "避免线程 sleep", r"thread::sleep", None, vec!["rust"]),
        ("custom/no-clone-str", "检查多余 clone", r"\.to_string\(\)\.clone\(\)", None, vec!["rust"]),
        ("custom/no-aws-key", "禁止 AWS Key", r"AKIA[0-9A-Z]{16}", None, vec![]),
        ("custom/no-http", "避免明文 http://", r"http://[^\s]+", Some(r"localhost|127\.0\.0\.1|example\.com"), vec![]),
        ("custom/no-select-star", "避免 SELECT *", r"(?i)\bSELECT\s+\*\s+FROM\b", None, vec![]),
        ("custom/no-eval", "禁止 eval", r"\beval\(", None, vec!["javascript", "typescript"]),
        ("custom/no-innerhtml", "禁止 innerHTML", r"\.innerHTML\s*=", None, vec!["javascript", "typescript"]),
    ];
    for (id, title, pat, ex, langs) in extras {
        rules.push(ReviewRule {
            id: id.into(),
            title: title.into(),
            engine: RuleEngine::Pattern,
            severity: Severity::Warning,
            category: "reliability".into(),
            languages: langs.into_iter().map(Into::into).collect(),
            paths: vec!["**/*".into()],
            exclude_paths: vec!["**/tests/**".into(), "**/target/**".into()],
            diff_triggers: vec![r"fn |if |let |const ".into()],
            tags: vec![],
            message: title.into(),
            note: None,
            pattern: Some(pat.into()),
            exclude_pattern: ex.map(Into::into),
            fix_replace: None,
            max_lines: None,
            ast_yaml: None,
            body: String::new(),
            enabled: true,
            scope: RuleScope::Project,
            source_path: None,
        });
    }
    rules
}

fn median_ms(samples: &mut [f64]) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[samples.len() / 2]
}

fn finding_keys(findings: &[ReviewFinding]) -> Vec<(String, String, usize, String)> {
    let mut keys: Vec<_> = findings
        .iter()
        .map(|f| (f.file_path.clone(), f.rule_id.clone(), f.line, f.fingerprint.clone()))
        .collect();
    keys.sort();
    keys
}

fn setup_temp_repo(file_count: usize, lines_per_file: usize) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let run = |args: &[&str]| {
        let out = Command::new("git")
            .args(args)
            .current_dir(dir.path())
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "git {:?} failed: {}",
            args,
            String::from_utf8_lossy(&out.stderr)
        );
    };
    run(&["init", "-b", "main"]);
    run(&["config", "user.email", "bench@example.com"]);
    run(&["config", "user.name", "Bench"]);

    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    for i in 0..file_count {
        let mut content = String::new();
        for l in 0..lines_per_file {
            content.push_str(&format!(
                "pub fn f_{i}_{l}(x: i32) -> i32 {{ let v = x + {l}; v }}\n"
            ));
        }
        std::fs::write(dir.path().join(format!("src/mod_{i:03}.rs")), content).unwrap();
    }
    run(&["add", "."]);
    run(&["commit", "-m", "initial"]);

    for i in 0..file_count {
        let path = dir.path().join(format!("src/mod_{i:03}.rs"));
        let mut content = std::fs::read_to_string(&path).unwrap();
        for k in 0..10 {
            if k == 3 {
                content.push_str(&format!(
                    "pub fn added_{i}_{k}(x: Option<i32>) -> i32 {{ x.unwrap() }}\n"
                ));
            } else if k == 7 {
                content.push_str(&format!("pub fn added_{i}_{k}() {{ // TODO: cleanup\n}}\n"));
            } else {
                content.push_str(&format!("pub fn added_{i}_{k}(x: i32) -> i32 {{ x + {k} }}\n"));
            }
        }
        std::fs::write(path, content).unwrap();
    }
    dir
}

/// Reference per-file git diff implementation matching the pre-optimization `collect_diffs`.
fn reference_collect_per_file(root: &Path, target: &ReviewTarget) -> usize {
    let run_git = |args: &[&str]| -> String {
        let out = Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned()
    };
    let names = match target {
        ReviewTarget::WorkingTree => {
            let mut set = std::collections::BTreeSet::new();
            for line in run_git(&["diff", "--name-only", "--diff-filter=ACMR"]).lines() {
                if !line.trim().is_empty() {
                    set.insert(line.trim().to_owned());
                }
            }
            for line in run_git(&["diff", "--cached", "--name-only", "--diff-filter=ACMR"]).lines() {
                if !line.trim().is_empty() {
                    set.insert(line.trim().to_owned());
                }
            }
            set
        }
        ReviewTarget::Staged => run_git(&["diff", "--cached", "--name-only", "--diff-filter=ACMR"])
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| l.trim().to_owned())
            .collect(),
        ReviewTarget::BranchDiff { base } => {
            let range = format!("{base}...HEAD");
            run_git(&["diff", "--name-only", "--diff-filter=ACMR", &range])
                .lines()
                .filter(|l| !l.trim().is_empty())
                .map(|l| l.trim().to_owned())
                .collect()
        }
    };
    let mut count = 0usize;
    for rel in &names {
        let _diff = match target {
            ReviewTarget::WorkingTree => run_git(&["diff", "HEAD", "-U3", "--", rel]),
            ReviewTarget::Staged => run_git(&["diff", "--cached", "-U3", "--", rel]),
            ReviewTarget::BranchDiff { base } => {
                let range = format!("{base}...HEAD");
                run_git(&["diff", "-U3", &range, "--", rel])
            }
        };
        let _content = std::fs::read_to_string(root.join(rel));
        count += 1;
    }
    count
}

#[test]
#[ignore = "manual performance benchmark"]
fn review_scan_performance() {
    let rules = realistic_ruleset();

    // (a) Deterministic temp git repo: 100 files x 500 lines x 20 rules
    let tmp = setup_temp_repo(100, 500);
    let target_tmp = ReviewTarget::WorkingTree;

    let mut ref_s1 = Vec::new();
    let mut fast_s1 = Vec::new();
    let mut ref_s2_added = Vec::new();
    let mut fast_s2_added = Vec::new();
    let mut ref_s2_mod = Vec::new();
    let mut fast_s2_mod = Vec::new();

    let mut tmp_files = Vec::new();
    for r in 0..5 {
        let t0 = Instant::now();
        let ref_count = reference_collect_per_file(tmp.path(), &target_tmp);
        ref_s1.push(t0.elapsed().as_secs_f64() * 1000.0);

        let t1 = Instant::now();
        let files = collect_diffs(tmp.path(), &target_tmp, &[]).unwrap();
        fast_s1.push(t1.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(files.len(), ref_count);

        let mut leg_added = Vec::new();
        let t2 = Instant::now();
        for f in &files {
            let (pat, _, _) = dispatch_rules_for_file(f, &rules);
            leg_added.extend(run_pattern_rules(f, &pat, DiffFilterMode::Added));
        }
        ref_s2_added.push(t2.elapsed().as_secs_f64() * 1000.0);

        let mut compiled_added = Vec::new();
        let t3 = Instant::now();
        let compiled = CompiledRuleSet::new(&rules);
        for f in &files {
            let dis = compiled.dispatch_for_file(f);
            compiled_added.extend(compiled.run_pattern_rules(f, &dis.pattern_rules, DiffFilterMode::Added));
        }
        fast_s2_added.push(t3.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(finding_keys(&compiled_added), finding_keys(&leg_added));

        let mut leg_mod = Vec::new();
        let t4 = Instant::now();
        for f in &files {
            let (pat, _, _) = dispatch_rules_for_file(f, &rules);
            leg_mod.extend(run_pattern_rules(f, &pat, DiffFilterMode::ModifiedFile));
        }
        ref_s2_mod.push(t4.elapsed().as_secs_f64() * 1000.0);

        let mut compiled_mod = Vec::new();
        let t5 = Instant::now();
        let compiled = CompiledRuleSet::new(&rules);
        for f in &files {
            let dis = compiled.dispatch_for_file(f);
            compiled_mod.extend(compiled.run_pattern_rules(f, &dis.pattern_rules, DiffFilterMode::ModifiedFile));
        }
        fast_s2_mod.push(t5.elapsed().as_secs_f64() * 1000.0);
        assert_eq!(finding_keys(&compiled_mod), finding_keys(&leg_mod));

        if r == 0 {
            tmp_files = files;
        }
    }
    let s1_ref = median_ms(&mut ref_s1);
    let s1_fast = median_ms(&mut fast_s1);
    let s2_a_ref = median_ms(&mut ref_s2_added);
    let s2_a_fast = median_ms(&mut fast_s2_added);
    let s2_m_ref = median_ms(&mut ref_s2_mod);
    let s2_m_fast = median_ms(&mut fast_s2_mod);
    eprintln!(
        "[OPTIMIZED tmp 100x500] files={} rules={} | stage1: {:.2}ms -> {:.2}ms ({:.1}x) | stage2_added: {:.2}ms -> {:.2}ms ({:.1}x) | stage2_mod: {:.2}ms -> {:.2}ms ({:.1}x) | e2e_added: {:.2}ms -> {:.2}ms ({:.1}x)",
        tmp_files.len(),
        rules.len(),
        s1_ref,
        s1_fast,
        s1_ref / s1_fast,
        s2_a_ref,
        s2_a_fast,
        s2_a_ref / s2_a_fast,
        s2_m_ref,
        s2_m_fast,
        s2_m_ref / s2_m_fast,
        s1_ref + s2_a_ref,
        s1_fast + s2_a_fast,
        (s1_ref + s2_a_ref) / (s1_fast + s2_a_fast),
    );

    // (b) Optional real repo benchmark (HEAD~15) if git history is deep enough.
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap();
    let has_head15 = Command::new("git")
        .args(["rev-parse", "--verify", "HEAD~15"])
        .current_dir(repo_root)
        .output()
        .is_ok_and(|o| o.status.success());
    if has_head15 {
        let target_real = ReviewTarget::BranchDiff { base: "HEAD~15".into() };
        let mut r_s1 = Vec::new();
        let mut r_s2_a = Vec::new();
        let mut r_s2_m = Vec::new();
        let mut r_files = 0;
        let mut r_findings_a = 0;
        let mut r_findings_m = 0;
        let ref_count = reference_collect_per_file(repo_root, &target_real);
        for run_idx in 0..5 {
            let t0 = Instant::now();
            let files = collect_diffs(repo_root, &target_real, &[]).unwrap();
            r_s1.push(t0.elapsed().as_secs_f64() * 1000.0);
            r_files = files.len();

            if run_idx == 0 {
                // Reference omits Cargo.lock/vendor/etc. ignores; verify new output is a clean subset.
                assert!(files.len() <= ref_count && files.len() > 0);
                let mut leg_a = Vec::new();
                let mut leg_m = Vec::new();
                for f in &files {
                    let (pat, _, _) = dispatch_rules_for_file(f, &rules);
                    leg_a.extend(run_pattern_rules(f, &pat, DiffFilterMode::Added));
                    leg_m.extend(run_pattern_rules(f, &pat, DiffFilterMode::ModifiedFile));
                }
                let compiled = CompiledRuleSet::new(&rules);
                let mut cmp_a = Vec::new();
                let mut cmp_m = Vec::new();
                for f in &files {
                    let dis = compiled.dispatch_for_file(f);
                    cmp_a.extend(compiled.run_pattern_rules(f, &dis.pattern_rules, DiffFilterMode::Added));
                    cmp_m.extend(compiled.run_pattern_rules(f, &dis.pattern_rules, DiffFilterMode::ModifiedFile));
                }
                assert_eq!(finding_keys(&cmp_a), finding_keys(&leg_a));
                assert_eq!(finding_keys(&cmp_m), finding_keys(&leg_m));
            }

            let t1 = Instant::now();
            let compiled = CompiledRuleSet::new(&rules);
            let mut fa = 0;
            for f in &files {
                let dis = compiled.dispatch_for_file(f);
                fa += compiled.run_pattern_rules(f, &dis.pattern_rules, DiffFilterMode::Added).len();
            }
            r_s2_a.push(t1.elapsed().as_secs_f64() * 1000.0);
            r_findings_a = fa;

            let t2 = Instant::now();
            let compiled = CompiledRuleSet::new(&rules);
            let mut fm = 0;
            for f in &files {
                let dis = compiled.dispatch_for_file(f);
                fm += compiled.run_pattern_rules(f, &dis.pattern_rules, DiffFilterMode::ModifiedFile).len();
            }
            r_s2_m.push(t2.elapsed().as_secs_f64() * 1000.0);
            r_findings_m = fm;
        }
        let s1 = median_ms(&mut r_s1);
        let s2a = median_ms(&mut r_s2_a);
        let s2m = median_ms(&mut r_s2_m);
        eprintln!(
            "[OPTIMIZED real HEAD~15] files={} rules={} | stage1={:.2}ms | stage2_added={:.2}ms (findings={}) | stage2_mod={:.2}ms (findings={}) | e2e_added={:.2}ms",
            r_files,
            rules.len(),
            s1,
            s2a,
            r_findings_a,
            s2m,
            r_findings_m,
            s1 + s2a,
        );
    }
}
