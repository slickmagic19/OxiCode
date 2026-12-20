fn main() {
    let path = std::path::PathBuf::from(r"C:\Users\Superior\.capy\work\kilo-test.jsonc");
    match oxicode::model_config::add_provider_model(
        &path,
        "openrouter",
        "https://openrouter.ai/api/v1",
        "sk-test",
        "anthropic/claude-sonnet-4",
        "Claude Sonnet 4",
    ) {
        Ok(()) => println!("provider added ok"),
        Err(e) => println!("error: {e}"),
    }
    let text = std::fs::read_to_string(&path).unwrap();
    println!(
        "providers now: {:?}",
        oxicode::model_config::providers(&text)
    );
}
