//! Test Explorer: workspace discovery for the four supported language
//! families, tree filtering, group command building and the watch scheduler.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use oxicode::test_runner::{
    build_command, build_file_command, build_workspace_command, discover_tree, filter_tree,
    Framework, WatchController,
};

fn temp(name: &str) -> PathBuf {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    let seq = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "oxicode-explorer-{name}-{}-{seq}",
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write(root: &Path, rel: &str, text: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(path, text).unwrap();
}

const RUST_SRC: &str = "\
pub fn helper() {}

#[test]
fn adds_two_numbers() {
    assert_eq!(1 + 1, 2);
}

#[tokio::test]
async fn streams_events() {
    let _ = 1;
}
";

const JS_TEST: &str = "\
describe(\"math\", () => {
  it(\"adds numbers\", () => { expect(1).toBe(1); });
  test('subtracts numbers', () => {});
});
";

const PY_TEST: &str = "\
def helper():
    pass

def test_parse():
    assert True

def test_other():
    assert True
";

const GO_TEST: &str = "\
package calc

func TestAdd(t *testing.T) {
}

func helper() {}
";

#[test]
fn discovers_tests_for_rust_js_python_and_go_and_skips_dependencies() {
    let root = temp("discover");
    write(&root, "rs/Cargo.toml", "[package]\nname = \"calc\"\n");
    write(&root, "rs/src/lib.rs", RUST_SRC);
    write(
        &root,
        "js/package.json",
        r#"{"scripts":{"test":"jest"},"devDependencies":{"jest":"^29"}}"#,
    );
    write(&root, "js/src/math.test.ts", JS_TEST);
    write(&root, "py/pyproject.toml", "[tool.pytest.ini_options]\n");
    write(&root, "py/tests/test_calc.py", PY_TEST);
    write(&root, "go/go.mod", "module example.com/calc\n");
    write(&root, "go/pkg/calc_test.go", GO_TEST);
    write(
        &root,
        "js/node_modules/junk/a.test.js",
        "it(\"ignored\", () => {});",
    );
    write(
        &root,
        "rs/target/debug/gen.rs",
        "#[test]\nfn ignored() {}\n",
    );

    let tree = discover_tree(&root);
    let rels: Vec<&str> = tree.files.iter().map(|f| f.rel.as_str()).collect();
    assert_eq!(
        rels,
        vec![
            "go/pkg/calc_test.go",
            "js/src/math.test.ts",
            "py/tests/test_calc.py",
            "rs/src/lib.rs"
        ]
    );
    let rust = tree
        .files
        .iter()
        .find(|f| f.rel == "rs/src/lib.rs")
        .unwrap();
    assert_eq!(rust.framework, Framework::Cargo);
    let names: Vec<&str> = rust.tests.iter().map(|t| t.name.as_str()).collect();
    assert_eq!(names, vec!["adds_two_numbers", "streams_events"]);
    assert_eq!(rust.tests[0].line, 3);

    let js = tree
        .files
        .iter()
        .find(|f| f.rel == "js/src/math.test.ts")
        .unwrap();
    assert_eq!(js.framework, Framework::Jest);
    assert_eq!(
        js.tests.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
        vec!["adds numbers", "subtracts numbers"]
    );

    let py = tree
        .files
        .iter()
        .find(|f| f.rel == "py/tests/test_calc.py")
        .unwrap();
    assert_eq!(py.framework, Framework::Pytest);
    assert_eq!(
        py.tests.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
        vec!["test_parse", "test_other"]
    );

    let go = tree
        .files
        .iter()
        .find(|f| f.rel == "go/pkg/calc_test.go")
        .unwrap();
    assert_eq!(go.framework, Framework::Go);
    assert_eq!(
        go.tests.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
        vec!["TestAdd"]
    );
    assert_eq!(tree.test_count(), 7);
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn filters_the_tree_by_test_name_and_by_file_path() {
    let root = temp("filter");
    write(&root, "Cargo.toml", "[package]\nname = \"x\"\n");
    write(&root, "src/lib.rs", RUST_SRC);
    write(&root, "pyproject.toml", "[tool.pytest.ini_options]\n");
    write(&root, "tests/test_calc.py", PY_TEST);
    let tree = discover_tree(&root);

    let by_name = filter_tree(&tree, "streams");
    assert_eq!(by_name.files.len(), 1);
    assert_eq!(by_name.files[0].rel, "src/lib.rs");
    assert_eq!(by_name.files[0].tests.len(), 1);
    assert_eq!(by_name.files[0].tests[0].name, "streams_events");

    let by_path = filter_tree(&tree, "test_calc");
    assert_eq!(by_path.files.len(), 1);
    assert_eq!(by_path.files[0].tests.len(), 2);

    let none = filter_tree(&tree, "no-such-test");
    assert!(none.files.is_empty());

    let all = filter_tree(&tree, "  ");
    assert_eq!(all.files.len(), tree.files.len());
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn builds_file_and_workspace_commands_per_framework() {
    let root = Path::new("/proj");

    let cargo_it = build_file_command(Framework::Cargo, root, &root.join("tests/math.rs"));
    assert_eq!(cargo_it.display(), "cargo test --test math -- --nocapture");
    let cargo_mod = build_file_command(Framework::Cargo, root, &root.join("src/math.rs"));
    assert_eq!(cargo_mod.display(), "cargo test math:: -- --nocapture");
    let cargo_lib = build_file_command(Framework::Cargo, root, &root.join("src/lib.rs"));
    assert_eq!(cargo_lib.display(), "cargo test -- --nocapture");
    let cargo_single = build_command(
        Framework::Cargo,
        root,
        Some(&root.join("tests/math.rs")),
        Some("adds_two"),
    );
    assert_eq!(
        cargo_single.display(),
        "cargo test --test math adds_two -- --nocapture"
    );
    assert_eq!(
        build_workspace_command(Framework::Cargo, root).display(),
        "cargo test -- --nocapture"
    );

    let jest_file = build_file_command(Framework::Jest, root, &root.join("src/math.test.ts"));
    assert_eq!(
        jest_file.display(),
        "npx jest --testPathPattern src/math.test.ts"
    );
    let jest_single = build_command(
        Framework::Jest,
        root,
        Some(&root.join("src/math.test.ts")),
        Some("adds numbers"),
    );
    assert_eq!(
        jest_single.display(),
        "npx jest --testPathPattern src/math.test.ts -t \"adds numbers\""
    );
    let vitest_file = build_file_command(Framework::Vitest, root, &root.join("src/math.test.ts"));
    assert_eq!(
        vitest_file.display(),
        "npx vitest run --testPathPattern src/math.test.ts"
    );

    let pytest_file = build_file_command(Framework::Pytest, root, &root.join("tests/test_math.py"));
    assert_eq!(
        pytest_file.display(),
        "python -m pytest tests/test_math.py -s"
    );

    let go_file = build_file_command(Framework::Go, root, &root.join("pkg/math_test.go"));
    assert_eq!(go_file.display(), "go test -v ./pkg");
    let go_single = build_command(
        Framework::Go,
        root,
        Some(&root.join("pkg/math_test.go")),
        Some("TestAdd"),
    );
    assert_eq!(go_single.display(), "go test -run ^TestAdd$ ./pkg");
    assert_eq!(
        build_workspace_command(Framework::Go, root).display(),
        "go test -v ./..."
    );

    let npm_file = build_file_command(Framework::Npm, root, &root.join("src/a.js"));
    assert_eq!(npm_file.display(), "npm test -- src/a.js");
}

#[test]
fn watch_controller_waits_after_a_run_and_signals_once() {
    let mut ctl = WatchController::default();
    ctl.delay = Duration::from_millis(600);
    let t0 = Instant::now();
    assert!(!ctl.poll(t0, true));
    assert!(!ctl.waiting());
    assert!(!ctl.poll(t0, false));
    assert!(ctl.waiting());
    assert!(!ctl.poll(t0 + Duration::from_millis(500), false));
    assert!(ctl.waiting());
    assert!(ctl.poll(t0 + Duration::from_millis(601), false));
    assert!(!ctl.waiting());
    // A new frame schedules the next wait; an active run clears it.
    assert!(!ctl.poll(t0 + Duration::from_millis(700), false));
    assert!(ctl.waiting());
    assert!(!ctl.poll(t0 + Duration::from_millis(800), true));
    assert!(!ctl.waiting());
    assert!(!ctl.poll(t0 + Duration::from_millis(900), false));
    ctl.clear();
    assert!(!ctl.waiting());
}
