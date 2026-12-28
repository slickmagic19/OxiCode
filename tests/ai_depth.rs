//! Integration tests for AI depth: per-session model persistence, @workspace
//! context, pending-edit overlay bookkeeping and prompt-template management.

use oxicode::agent::pending::PendingEdits;
use oxicode::agent::sessions::SessionStore;
use oxicode::agent::workspace_context::{block, build, has_workspace_mention, DEFAULT_BUDGET};
use oxicode::config::{
    delete_template, load_templates_from, move_template, save_templates_to, update_template,
    upsert_template, ModelChoice, PromptTemplate,
};
use oxicode::symbols::SymbolIndex;

#[test]
fn session_model_choice_persists_in_the_store() {
    let mut store = SessionStore::new();
    store.ensure_record("ses_model", 1_000);
    store.set_model(
        "ses_model",
        Some(ModelChoice {
            provider_id: "anthropic".into(),
            model_id: "claude-sonnet-4".into(),
        }),
    );
    let json = store.to_json();
    let restored = SessionStore::parse(&json);
    let rec = restored.find("ses_model").expect("record survives");
    assert_eq!(
        rec.model,
        Some(ModelChoice {
            provider_id: "anthropic".into(),
            model_id: "claude-sonnet-4".into(),
        })
    );
    // An empty choice is Auto, not "unset".
    let mut store = restored;
    store.set_model(
        "ses_model",
        Some(ModelChoice {
            provider_id: String::new(),
            model_id: String::new(),
        }),
    );
    let again = SessionStore::parse(&store.to_json());
    let rec = again.find("ses_model").unwrap();
    assert!(rec.model.is_some());
    assert!(rec.model.as_ref().unwrap().model_id.is_empty());

    // Older stores without the field load with no per-session model.
    let legacy = r#"{"sessions":[{"id":"old","title":"Legacy chat"}]}"#;
    let old = SessionStore::parse(legacy);
    assert_eq!(old.find("old").and_then(|r| r.model.clone()), None);
}

#[test]
fn pending_edit_overlay_records_stats_and_apply() {
    let dir = std::env::temp_dir().join(format!("oxicode-aidepth-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("lib.rs");
    std::fs::write(&file, "fn a() {}\n").unwrap();
    let mut pending = PendingEdits::new();
    let id = pending
        .stage(
            Some("s1"),
            file.clone(),
            "lib.rs".into(),
            oxicode::checkpoints::PreTurn::Content(b"fn a() {}\n".to_vec()),
            b"fn a() {}\nfn b() {}\n".to_vec(),
        )
        .expect("staged");
    assert_eq!(std::fs::read_to_string(&file).unwrap(), "fn a() {}\n");
    assert_eq!(pending.len(), 1);
    assert_eq!(pending.edits()[0].added, 1);
    assert_eq!(pending.edits()[0].removed, 0);
    let applied = pending.apply(id).unwrap();
    assert_eq!(applied.rel, "lib.rs");
    assert_eq!(
        std::fs::read_to_string(&file).unwrap(),
        "fn a() {}\nfn b() {}\n"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn workspace_context_covers_workspace_under_budget() {
    let dir = std::env::temp_dir().join(format!("oxicode-aidepth-ws-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("README.md"), "# demo\n").unwrap();
    std::fs::write(
        dir.join("src").join("main.rs"),
        "fn main() {}\nstruct App;\n",
    )
    .unwrap();
    std::fs::write(dir.join("src").join("util.py"), "def helper():\n    pass\n").unwrap();
    let index = SymbolIndex::build(&dir);
    let ctx = build(&dir, &index, DEFAULT_BUDGET);
    assert!(ctx.contains("## Top-level files"), "{ctx}");
    assert!(ctx.contains("src/"), "{ctx}");
    assert!(ctx.contains("README.md"), "{ctx}");
    assert!(ctx.contains("## Languages"), "{ctx}");
    assert!(ctx.contains("Rust"), "{ctx}");
    assert!(ctx.contains("## Key symbols"), "{ctx}");
    assert!(ctx.contains("main"), "{ctx}");
    assert!(ctx.chars().count() <= DEFAULT_BUDGET);
    let prompt = "Summarise the project @workspace";
    assert!(has_workspace_mention(prompt));
    let full = format!("{prompt}{}", block(&dir, &index, 500));
    assert!(full.contains("Workspace context:"));
    assert!(full.chars().count() <= prompt.chars().count() + 500 + 40);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn template_manager_crud_reorder_round_trip() {
    let dir = std::env::temp_dir().join(format!("oxicode-aidepth-tpl-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("prompt_templates.json");
    let mut list: Vec<PromptTemplate> = Vec::new();
    assert!(upsert_template(&mut list, "Explain", "Explain this code"));
    assert!(upsert_template(&mut list, "Review", "Review this diff"));
    assert!(upsert_template(&mut list, "Test", "Write tests"));
    assert!(update_template(
        &mut list,
        2,
        "Tests",
        "Write unit tests with edge cases"
    ));
    assert!(move_template(&mut list, 2, 0));
    assert!(delete_template(&mut list, "Explain"));
    save_templates_to(&path, &list);
    let loaded = load_templates_from(&path);
    assert_eq!(
        loaded.iter().map(|t| t.name.as_str()).collect::<Vec<_>>(),
        vec!["Tests", "Review"]
    );
    assert_eq!(loaded[0].prompt, "Write unit tests with edge cases");
    assert_eq!(loaded[1].prompt, "Review this diff");
    let _ = std::fs::remove_dir_all(&dir);
}
